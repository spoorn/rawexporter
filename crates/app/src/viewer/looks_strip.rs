//! The looks strip, under the photo in edit mode: a bar with the groups of looks, then a row of
//! tiles, None and Previous first, then the looks of the group picked, each a thumbnail of the
//! photo with that look alone. The last group, My looks, starts with Save as Look…, then the
//! user's own looks, newest first, each with Rename… and Delete… in its right-click menu. The row
//! scrolls sideways, the mouse wheel's way too.
//!
//! The photo shows a tile's look while the pointer rests on it ([`StripEvent::Preview`]), and a
//! click picks it ([`StripEvent::Pick`]), at 100% with the sliders kept, as the edit panel's look
//! says. The strip folds to its bar, giving the photo the room, and the bar names the look picked
//! then. The group shown stays as it was left this session; whether the strip is folded, in the
//! settings, as Show Looks leaves it.

use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, EventEmitter, FontWeight, Global,
    ObjectFit, RenderImage, ScrollHandle, SharedString, Subscription, TestSupportExt as _, Window,
    div, img, point, px,
};
use imangoe_core::grade::{GROUPS, Grade, looks};

use super::edit::Picked;
use super::look_thumbnails::LookThumbnails;
use super::my_looks;
use crate::commands;
use crate::name_dialog::{self, Request, Rules};
use crate::settings::AppSettings;

/// A look's tile, in logical pixels: its thumbnail, 3:2 as the camera's photos.
const TILE_WIDTH: f32 = 96.;
const TILE_HEIGHT: f32 = 64.;
/// The height of the strip's bar, with the groups or, folded, the look picked.
const BAR_HEIGHT: f32 = 34.;
/// The name of the last group of looks: the user's own.
const MY_LOOKS: &str = "My looks";
/// The place of My looks among the groups, after the built-in ones.
pub const MY_LOOKS_GROUP: usize = GROUPS.len();
/// The tiles before a group's looks in the row: None, Previous and the line after them.
const LEADING_TILES: usize = 3;

/// What a tile gives the edit: no look, the last edit left, whole, or a look.
#[derive(Debug, Clone, PartialEq)]
pub enum Tile {
    NoLook,
    Previous,
    Look(Picked),
}

/// What the strip tells the viewer.
#[derive(Debug, Clone, PartialEq)]
pub enum StripEvent {
    /// A tile was clicked: the edit takes its look.
    Pick(Tile),
    /// The pointer came onto a tile, or left the tiles: the photo shows the tile's look
    /// meanwhile, or the edit again.
    Preview(Option<Tile>),
    /// Save as Look… was clicked.
    SaveLook,
    /// The fold button was clicked: the strip folds to its bar, or opens, as Show Looks does.
    Fold,
}

/// The group of looks the strip shows, by its place in `GROUPS`, or after them, My looks: kept
/// for the session.
struct LookGroup(usize);

impl Global for LookGroup {}

/// The name of `look`, as its tile says it: a look of My looks deleted since it was picked has
/// none left.
pub fn look_name(look: Option<&Picked>, cx: &App) -> SharedString {
    match look {
        None => "None".into(),
        Some(Picked::BuiltIn(at)) => looks()
            .get(*at)
            .map(|look| SharedString::from(look.name))
            .unwrap_or_default(),
        Some(Picked::Mine { id, .. }) => my_looks::mine(cx)
            .iter()
            .find(|look| look.id == *id)
            .map(|look| SharedString::from(look.name.clone()))
            .unwrap_or_else(|| "Deleted look".into()),
    }
}

/// The group `look` is in, by its place among the groups: My looks after the built-in ones.
pub fn group_of(look: &Picked) -> Option<usize> {
    match look {
        Picked::BuiltIn(at) => {
            let group = looks().get(*at)?.group;
            GROUPS.iter().position(|each| *each == group)
        }
        Picked::Mine { .. } => Some(MY_LOOKS_GROUP),
    }
}

/// The name of the group at `at`, as its button says it.
pub fn group_name(at: usize) -> &'static str {
    GROUPS.get(at).copied().unwrap_or(MY_LOOKS)
}

pub struct LooksStrip {
    thumbnails: Entity<LookThumbnails>,
    /// The look the edit has, which its tile outlines.
    picked: Option<Picked>,
    /// Whether the edit changes the photo, so Save as Look… has something to save.
    changes: bool,
    /// Whether Previous has an edit to give.
    has_previous: bool,
    /// The tile the pointer is on, whose look the photo shows meanwhile.
    hovered: Option<Tile>,
    /// The row of tiles, which scrolls sideways.
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<StripEvent> for LooksStrip {}

impl LooksStrip {
    /// A strip of the looks `thumbnails` are made for, with Previous offered when there's a last
    /// edit to give.
    pub fn new(
        thumbnails: Entity<LookThumbnails>,
        has_previous: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            cx.observe(&thumbnails, |_, _, cx| cx.notify()),
            // Folded or opened, and My looks saved, renamed or deleted.
            cx.observe_global::<AppSettings>(|_, cx| cx.notify()),
        ];
        Self {
            thumbnails,
            picked: None,
            changes: false,
            has_previous,
            hovered: None,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// The group shown.
    fn group(cx: &App) -> usize {
        cx.try_global::<LookGroup>()
            .map_or(0, |group| group.0)
            .min(MY_LOOKS_GROUP)
    }

    /// Whether the strip shows its tiles, or only its bar.
    pub fn is_open(cx: &App) -> bool {
        AppSettings::get(cx).looks_strip
    }

    /// Takes the look the edit has, and whether the edit changes the photo.
    pub fn show_edit(&mut self, picked: Option<Picked>, changes: bool, cx: &mut Context<Self>) {
        if self.picked != picked || self.changes != changes {
            self.picked = picked;
            self.changes = changes;
            cx.notify();
        }
    }

    /// Shows the group of the look picked, with its tile in view.
    pub fn browse(&mut self, cx: &mut Context<Self>) {
        let Some(look) = self.picked.clone() else {
            return;
        };
        let Some(group) = group_of(&look) else {
            return;
        };
        self.show_group(group, cx);
        let at = match &look {
            Picked::BuiltIn(at) => {
                let name = group_name(group);
                looks()
                    .iter()
                    .enumerate()
                    .filter(|(_, each)| each.group == name)
                    .position(|(each, _)| each == *at)
            }
            // After Save as Look…, the newest first.
            Picked::Mine { id, .. } => my_looks::mine(cx)
                .iter()
                .rev()
                .position(|each| each.id == *id)
                .map(|at| at + 1),
        };
        if let Some(at) = at {
            self.scroll.scroll_to_item(LEADING_TILES + at);
        }
    }

    /// Shows My looks from the start, where a look just saved is.
    pub fn show_mine(&mut self, cx: &mut Context<Self>) {
        self.show_group(MY_LOOKS_GROUP, cx);
    }

    /// Shows the group at `group`, from its first look.
    fn show_group(&mut self, group: usize, cx: &mut Context<Self>) {
        if Self::group(cx) != group {
            cx.set_global(LookGroup(group));
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
        cx.notify();
    }

    /// Forgets the tile the pointer was on, as the strip folds: the viewer shows the edit again.
    pub fn forget_hover(&mut self) {
        self.hovered = None;
    }

    /// The pointer came onto `tile`, or left it.
    fn hover(&mut self, tile: Tile, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            if self.hovered.as_ref() != Some(&tile) {
                self.hovered = Some(tile.clone());
                cx.emit(StripEvent::Preview(Some(tile)));
            }
        } else if self.hovered.as_ref() == Some(&tile) {
            self.hovered = None;
            // Onto the next tile, the pointer says so in the same move, sooner or later: the
            // photo goes back to the edit only if it's on none.
            let strip = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = strip.update(cx, |strip, cx| {
                    if strip.hovered.is_none() {
                        cx.emit(StripEvent::Preview(None));
                    }
                });
            });
        }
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
        name_dialog::open_dialog(
            request,
            move |named, _, cx| my_looks::rename(id, named.name, cx),
            window,
            cx,
        );
    }

    /// Asks before deleting the look of My looks with the id `id`. Its thumbnail goes with it;
    /// an edit made with it stays as it is.
    fn delete_look(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = my_looks::mine(cx)
            .iter()
            .find(|look| look.id == id)
            .map(|look| look.name.clone())
        else {
            return;
        };
        let thumbnails = self.thumbnails.downgrade();
        my_looks::ask_to_delete(
            &name,
            move |_, cx| {
                my_looks::delete(id, cx);
                let _ = thumbnails.update(cx, |thumbnails, cx| thumbnails.forget_mine(id, cx));
            },
            window,
            cx,
        );
    }

    /// The bar: the groups, or folded, the look picked, then the button that folds or opens the
    /// strip.
    fn render_bar(&self, open: bool, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let shown = Self::group(cx);
        let picked_group = self.picked.as_ref().and_then(group_of);
        let middle = if open {
            h_flex()
                .id("looks-groups")
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .overflow_x_scroll()
                .children((0..=MY_LOOKS_GROUP).map(|at| {
                    let name = group_name(at);
                    // The group of the look picked says so while another is shown.
                    let label = if picked_group == Some(at) && at != shown {
                        SharedString::from(format!("{name} •"))
                    } else {
                        SharedString::from(name)
                    };
                    Button::new(("edit-look-group", at))
                        .label(label)
                        .ghost()
                        .xsmall()
                        .selected(at == shown)
                        .on_click(cx.listener(move |strip, _: &ClickEvent, _, cx| {
                            strip.show_group(at, cx);
                        }))
                }))
                .into_any_element()
        } else {
            let name = look_name(self.picked.as_ref(), cx);
            div()
                .id("looks-picked")
                .test_support()
                .aria_label(name.clone())
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(name)
                .into_any_element()
        };
        let fold = Button::new("looks-fold")
            .icon(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronUp
            })
            .ghost()
            .xsmall()
            .tooltip(commands::tooltip("Show Looks"))
            .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(StripEvent::Fold)));
        h_flex()
            .flex_none()
            .h(px(BAR_HEIGHT))
            .gap_2()
            .pl_3()
            .pr_1p5()
            .child(
                div()
                    .flex_none()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Looks"),
            )
            .child(middle)
            .child(fold)
    }

    /// The row of tiles: None, Previous, then the group's looks, or Save as Look… and My looks.
    fn render_tiles(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let thumbnails = self.thumbnails.read(cx);
        let mut tiles = vec![
            self.render_tile(
                "edit-look-none",
                "None".into(),
                thumbnails.none(),
                self.picked.is_none(),
                true,
                Some("The photo as it is, with the sliders".into()),
                Tile::NoLook,
                cx,
            ),
            self.render_tile(
                "edit-look-previous",
                "Previous".into(),
                thumbnails.previous(),
                false,
                self.has_previous,
                Some("The last edit, whole".into()),
                Tile::Previous,
                cx,
            ),
            div()
                .flex_none()
                .w(px(1.))
                .h(px(TILE_HEIGHT))
                .bg(theme.border)
                .into_any_element(),
        ];
        let group = Self::group(cx);
        if group == MY_LOOKS_GROUP {
            tiles.extend(self.render_my_looks(cx));
        } else {
            let name = group_name(group);
            tiles.extend(
                looks()
                    .iter()
                    .enumerate()
                    .filter(|(_, each)| each.group == name)
                    .map(|(at, each)| {
                        let look = Picked::BuiltIn(at);
                        self.render_tile(
                            ElementId::from(("edit-look", at)),
                            each.name.into(),
                            thumbnails.look(at),
                            self.picked.as_ref() == Some(&look),
                            true,
                            Some(each.does.into()),
                            Tile::Look(look),
                            cx,
                        )
                    }),
            );
        }
        h_flex()
            .id("looks-tiles")
            .flex_none()
            .w_full()
            .items_start()
            .gap_2()
            .px_3()
            .pb_2()
            .overflow_x_scroll()
            .track_scroll(&self.scroll)
            .children(tiles)
    }

    /// Save as Look…, then My looks, the newest first, each with Rename… and Delete… in its
    /// right-click menu, or while there are none, what they're for.
    fn render_my_looks(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme();
        // A tile of its own, its button where a thumbnail is, its name under it.
        let save = v_flex()
            .flex_none()
            .w(px(TILE_WIDTH))
            .gap_1()
            .when(!self.changes, |tile| tile.opacity(0.5))
            .child(
                div()
                    .w(px(TILE_WIDTH))
                    .h(px(TILE_HEIGHT))
                    .rounded(theme.radius)
                    .border_1()
                    .border_dashed()
                    .border_color(theme.border)
                    .child(
                        Button::new("edit-save-look")
                            .icon(IconName::Plus)
                            .ghost()
                            .size_full()
                            .tooltip(commands::tooltip("Save as Look…"))
                            .disabled(!self.changes)
                            .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                                cx.emit(StripEvent::SaveLook);
                            })),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_center()
                    .truncate()
                    .text_color(theme.muted_foreground)
                    .child("Save as Look…"),
            )
            .into_any_element();
        let mine = my_looks::mine(cx);
        if mine.is_empty() {
            let none = div()
                .id("edit-my-looks-none")
                .test_support()
                .flex_none()
                .max_w(px(TILE_WIDTH * 2.))
                .h(px(TILE_HEIGHT))
                .flex()
                .items_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Save an edit as a look to use it on other photos.")
                .into_any_element();
            return vec![save, none];
        }
        let picked = match &self.picked {
            Some(Picked::Mine { id, .. }) => Some(*id),
            _ => None,
        };
        let strip = cx.weak_entity();
        let thumbnails = self.thumbnails.read(cx);
        let tiles = mine.iter().rev().map(|look| {
            let id = look.id;
            let grades: Arc<[Grade]> = look.grades.clone().into();
            let name = SharedString::from(look.name.clone());
            let tile = self.render_tile(
                ("edit-my-look", id as usize),
                name.clone(),
                thumbnails.mine(id),
                picked == Some(id),
                true,
                Some(name),
                Tile::Look(Picked::Mine { id, grades }),
                cx,
            );
            let strip = strip.clone();
            div()
                .id(("edit-my-look-menu", id as usize))
                .flex_none()
                .child(tile)
                .context_menu(move |menu, _, _| {
                    let (rename, delete) = (strip.clone(), strip.clone());
                    menu.item(
                        PopupMenuItem::new("Rename…").on_click(move |_, window, cx| {
                            let _ =
                                rename.update(cx, |strip, cx| strip.rename_look(id, window, cx));
                        }),
                    )
                    .item(
                        PopupMenuItem::new("Delete…").on_click(move |_, window, cx| {
                            let _ =
                                delete.update(cx, |strip, cx| strip.delete_look(id, window, cx));
                        }),
                    )
                })
                .into_any_element()
        });
        std::iter::once(save).chain(tiles).collect()
    }

    /// A tile to pick a look by: its thumbnail, if it's made, and its name under it, outlined
    /// while it's picked. The photo shows its look while the pointer is on it.
    #[allow(clippy::too_many_arguments)]
    fn render_tile(
        &self,
        id: impl Into<ElementId>,
        name: SharedString,
        image: Option<Arc<RenderImage>>,
        picked: bool,
        enabled: bool,
        tooltip: Option<SharedString>,
        tile: Tile,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let border = if picked {
            theme.primary
        } else {
            theme.transparent
        };
        // Not the border color, which the dark theme gives the tile's own background too.
        let hover_border = if picked {
            theme.primary
        } else {
            theme.muted_foreground.opacity(0.5)
        };
        let label = name.clone();
        let (clicked, hovered) = (tile.clone(), tile);
        v_flex()
            .id(id)
            .test_support()
            .aria_label(if picked {
                SharedString::from(format!("{name} (picked)"))
            } else {
                name.clone()
            })
            .group("look-tile")
            .flex_none()
            .w(px(TILE_WIDTH))
            .gap_1()
            .when(!enabled, |tile| tile.opacity(0.5))
            .when(enabled, |tile| {
                tile.cursor_pointer()
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                        cx.emit(StripEvent::Pick(clicked.clone()));
                    }))
                    .on_hover(cx.listener(move |strip, entered: &bool, _, cx| {
                        strip.hover(hovered.clone(), *entered, cx);
                    }))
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
                    .when(enabled, |thumbnail| {
                        thumbnail.group_hover("look-tile", move |thumbnail| {
                            thumbnail.border_color(hover_border)
                        })
                    })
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
                    .group_hover("look-tile", |name| name.text_color(theme.foreground))
                    .child(label),
            )
            .into_any_element()
    }
}

impl Render for LooksStrip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let open = Self::is_open(cx);
        v_flex()
            .id("looks-strip")
            .test_support()
            .aria_label(if open { "Looks" } else { "Looks, folded" })
            .flex_none()
            .w_full()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(self.render_bar(open, cx))
            .when(open, |strip| strip.child(self.render_tiles(cx)))
    }
}
