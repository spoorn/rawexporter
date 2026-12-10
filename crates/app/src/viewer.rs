//! The viewer: one photo of the open folder, in place of the browser, with a toolbar and a status
//! bar of its own. Left and Right, and the mouse's back and forward buttons, step through the
//! folder's photos in the browser's order, and Esc goes back to the browser, which has the last
//! photo seen selected. F11 shows the photo alone on black, filling the screen.
//!
//! Formats Side by Side shows the photo with the folder's other photos of the same name, such as
//! the HIF the camera wrote with an ARW, each in a cell of the pane with its name in a corner.
//! They zoom and pan together, and stepping goes from name to name. Step by Shot steps from name
//! to name too, with the photo shown alone. Either way, a step opens the next name's photo in the
//! format open, or its first photo when it has none in that format. The toolbar has the three
//! ways of stepping as one control, the one on in the accent. Stepping by shot alone, it names
//! the format shown, with a menu of the shot's photos to show in its place, as Up and Down do, at
//! the same zoom, and the photo's name is in the pane's corner.
//!
//! Delete asks the browser to delete the photos shown, or a cell's button the one in it; stepping
//! by shot, every photo of the name. Once they're gone, the next photo shows, or the previous one
//! past the last.
//!
//! The file commands, such as Copy, Rename… and Properties, go to the browser too: from the
//! keys for the photo open, or the photos shown, and from the right-click menu for the photo
//! under the pointer. A photo renamed stays on screen under its new name.
//!
//! The photo starts fitted to the pane. The mouse wheel zooms around the pointer, as a touchpad's
//! pinch does, and a double-click switches between Fit and 100% at that point. Dragging pans, as
//! two fingers on a touchpad do. Zoom In, Zoom Out, Fit to Window and 100% are commands too.
//!
//! Edit Photo opens the edit panel beside the photo, which is shown alone and in the window while
//! editing, and doesn't step, with the looks strip under it; Edit Whole Shot edits every format
//! of its name with one edit, side by side. The panel's edge drags to make it wider or narrower.
//! The photos follow the panel: their pictures are graded again, in the background, whenever the
//! edit changes, through the edit's table, which is quick, and so they do while the pointer rests
//! on a look's tile in the strip, which shows that look meanwhile. Zoomed in, the sharper
//! pictures are graded once the edit keeps still. The last graded picture stays on screen
//! meanwhile. Ctrl+Z and Ctrl+Y go through the edit's own history, Copy copies the edit as a
//! JPEG, Save as JPEG… has the browser save it in a folder it asks for, and Save as Look… keeps it
//! as one of My looks. Esc leaves edit mode, asking first about an edit that hasn't been saved.
//!
//! A rail of tools on the photo's left has Crop, which C opens too, from the viewer as well. While
//! it's open, the photo shows whole, turned as the edit says, with the crop over it to drag: its
//! handles, its middle to move it, or outside it to draw a new one. Enter or Done applies it, and
//! Esc or Cancel takes back what was done in it. Once applied, the photo shows cropped, and the
//! zoom, the status bar and the panel's histogram go by the crop. Its pictures are still of the
//! whole photo, cut out and turned in the background like the grading, the last picture staying on
//! screen until one for the new frame is made.
//!
//! An edit's retouches, made of the whole photo upright, come before all that: each picture has
//! them made first, the crop chosen or not, but for the original. A Remove's fill is made in the
//! background at the full size, as a JPEG saved has it, and shows once it lands, a smaller size
//! first; Save as JPEG and Copy take the fills made rather than filling again. While the Lasso,
//! the Brush or the Wand is open, each layer has a numbered pin on the photo, which picks it, and
//! the action bar beside the selection adds the selection to the layer picked, or takes it away.
//! The area of the layer the pointer is on, in the panel or on its pin, is tinted.
//!
//! A photo shows first as the quick picture built into it, if it has one, then as a picture the
//! size it's fitted at. Zoomed in, it's drawn from its full picture, or below 50% from a copy of
//! that shrunk to the zoom. All are made in the background. Meanwhile the photos before and after
//! it get the picture Fit draws made ahead, so a step shows the next one at once. Stepping keeps
//! the last photos on screen until the next ones have pictures, so the pane doesn't flash empty in
//! between, and a held key decodes only the photos it stops on. Only the pictures the last frame
//! drew have copies on the GPU.

mod crop;
mod curves;
mod edit;
mod edit_panel;
mod fills;
mod look_thumbnails;
mod looks_strip;
mod my_looks;
mod pictures;
mod selection;
mod state;
mod tools;
mod unsaved;

use std::collections::{HashMap, VecDeque};
use std::mem;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, ContentMask, Context, Corners, CursorStyle, DispatchPhase,
    Div, Entity, EntityId, EventEmitter, FocusHandle, Focusable, FontWeight, Global, Hitbox, Hsla,
    ImageId, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    NavigationDirection, PinchEvent, Pixels, Point, RenderImage, ScrollDelta, ScrollEvent,
    SharedString, Subscription, Task, TestSupportExt as _, Window, black, canvas, div, point, px,
    size, white,
};
use image::{Frame, ImageBuffer};
use imangoe_core::browse::Entry;
use imangoe_core::format::ImageFormat;
use imangoe_core::geometry::{Geometry, Turn, gather};
use imangoe_core::grade::{ChannelOrder, Edit, Histogram};
use imangoe_core::retouch::{
    self, Area, Engines, Kind, Op, PatchKey, Patches, PhotoKey, Retouch, Shape,
};

use crate::browser::{Job, job_status, notice};
use crate::commands::{
    self, ActualSize, AdjustSelection, ApplyCrop, Availability, BlurSelection, CancelCrop,
    ClosePhoto, ContextItem, ContextMenu, CopyAsJpeg, CopyFiles, CopyPath, CopyTo, CropPhoto,
    DeletePhoto, DoneEditing, DropSelection, EditPhoto, EditWholeShot, FileAction, FirstPhoto,
    FitToWindow, FlipHorizontal, FlipVertical, FullPhoto, LargerBrush, LastPhoto, MoveTo,
    NextFormat, NextPhoto, PixelateSelection, PreviousFormat, PreviousPhoto, Redo, RemoveSelection,
    Rename, ResetCrop, ResetEdit, RotateLeft, RotateRight, SaveAsJpeg, SaveAsLook, ShowInExplorer,
    ShowLooks, ShowOriginal, ShowPhotoDetails, ShowProperties, SmallerBrush, StepByPhoto,
    SwapCropOrientation, ToggleFullScreen, ToggleSideBySide, ToggleStepByShot, Undo, UseBrush,
    UseHeal, UseLasso, UseWand, VIEWER_CONTEXT, VIEWER_CROPPING_CONTEXT, VIEWER_EDITING_CONTEXT,
    VIEWER_RETOUCHING_CONTEXT, ZoomIn, ZoomOut,
};
use crate::settings::AppSettings;
pub use crop::Aspect;
use crop::Grip;
pub use edit::Adjustments;
pub use edit::AreaOf;
pub use edit::Tool;
use edit::{BLUR_START, PIXELATE_START, Showing};
#[cfg(test)]
pub use edit::{
    Control, EditState, MixSetting, PanelSection, Picked, RetouchControl, TintSetting, ToneRange,
};
use edit_panel::{EditPanel, PanelEvent, Subject};
#[cfg(test)]
pub use edit_panel::{MAX_CURVE_SIDE, ROWS_FROM, open_sections};
use fills::Fill;
use look_thumbnails::LookThumbnails;
use looks_strip::{LooksStrip, StripEvent, Tile};
use pictures::{First, Grading, Have, Picture, Wanted};
pub use selection::Making;
use selection::{Drawn, Pen, Selection};
pub(crate) use state::LINES_PER_NOTCH;
use state::{Cell, ImageBounds, PictureSize, Zoom, extension_of};
pub use state::{KeptFormat, Step, Stepping, ViewerState};
use tools::{CROP_MARGIN, CropOverlay, DRAW_AFTER, HANDLE_REACH, LEAST_CROP, RetouchOverlay};
use unsaved::Answer;

/// How long a photo may take to show before "Loading…" does, as in the browser.
const LOADING_NOTICE_DELAY: Duration = Duration::from_millis(300);
/// How long the pane has to keep its size before a picture is made for it, so resizing the
/// window doesn't decode the photo again at every step of the drag.
const RESIZE_SETTLE_DELAY: Duration = Duration::from_millis(150);
/// How long the zoom has to keep still before a copy of the full picture is made at its level,
/// so turning the wheel doesn't shrink the photo again at every notch.
const ZOOM_SETTLE_DELAY: Duration = Duration::from_millis(150);
/// Steps closer together than this pass photos by, as a held key does about every 30 ms; presses
/// come further apart. Nothing new is decoded until stepping has stopped this long, so a held key
/// decodes only the photo it stops on, though a photo made ahead still shows at once. The previews
/// decode in 25 to 55 ms, so going by whether the photo left had shown keeps up with a held key,
/// decoding nearly every photo it passes.
const STEP_SETTLE_DELAY: Duration = Duration::from_millis(100);
/// How long the edit has to keep still before the picture zoomed in past Fit is graded, so a
/// slider dragged grades only the fitted picture at every step, as it's quick.
const EDIT_SETTLE_DELAY: Duration = Duration::from_millis(150);
/// How often the shimmer over the areas waiting for their fills steps.
const SHIMMER_STEP: Duration = Duration::from_millis(60);
/// How long the picture of a selection is, the whole photo upright, on its longer side: its fill
/// on screen, whose edge is the lassos drawn over it.
const SELECTION_SIDE: u32 = 1024;
/// How much of the selection's color its fill has.
const SELECTION_OPACITY: f32 = 0.3;
/// The color what the wand picked of a retouch marked, or waiting for its fill, is drawn in:
/// white at about a third, as a stroke marked is.
const VEIL_COLOR: [u8; 4] = [255, 255, 255, 90];
/// The colors the area of the layer the pointer is on is tinted with, BGRA: white at a quarter
/// inside, and along its edge a white line with a darker one inside it, which show on light and
/// dark alike.
const TINT_FILL: [u8; 4] = [255, 255, 255, 64];
const TINT_LINE: [u8; 4] = [255, 255, 255, 255];
const TINT_SHADE: [u8; 4] = [0, 0, 0, 120];
/// How wide a layer's pin is, in logical pixels, and how far apart pins that would be over each
/// other are put.
const PIN_SIDE: f32 = 20.;
const PIN_GAP: f32 = 2.;
/// More of the photo than this, a Remove is slow and fills less well: the user is told so.
const LARGE_REMOVE: f64 = 0.15;
/// About how large the action bar beside the selection is, in logical pixels, until it's been
/// drawn and measured, to keep it inside the pane, and how far it keeps from the selection and
/// the pane's edges.
const BAR_SIZE: (f64, f64) = (360., 38.);
const BAR_GAP: f64 = 8.;
/// The ways the viewer steps, in the toolbar's order, each with its button's id, icon and label,
/// and its command.
const STEPPINGS: [(Stepping, &str, Lucide, &str, &str); 3] = [
    (
        Stepping::Photo,
        "viewer-step-by-photo",
        Lucide::Image,
        "Photo",
        "Step by Photo",
    ),
    (
        Stepping::Shot,
        "viewer-step-by-shot",
        Lucide::Layers,
        "Shot",
        "Step by Shot",
    ),
    (
        Stepping::SideBySide,
        "viewer-side-by-side",
        Lucide::Columns2,
        "Side by side",
        "Formats Side by Side",
    ),
];
/// A window narrower than this, in logical pixels, shows the ways of stepping as icons alone, so
/// the toolbar fits a window 640 wide.
const NARROW_TOOLBAR: f32 = 860.;

/// What the viewer tells the browser.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewerEvent {
    /// It moved on to the photo at this path.
    Showing(PathBuf),
    /// The user asked to delete these photos, which the browser asks about first.
    Delete(Vec<PathBuf>),
    /// The user asked for a file command on these photos, which the browser runs: from the keys,
    /// on the photo open or those shown; from the menu, on the photo under the pointer.
    Act(FileAction, Vec<PathBuf>),
    /// The user asked to save the edit as a JPEG, which the browser asks a name for, then saves,
    /// telling the viewer through [`Viewer::saving`].
    SaveEdit(Box<SaveEdit>),
    /// The user asked to put a JPEG of the photo at `photo` as `edit` grades it on the clipboard.
    CopyEdit {
        photo: PathBuf,
        edit: Box<Edit>,
    },
    /// The user pressed Cancel on the job the status bar shows.
    CancelJob,
    /// A Remove that asked for LaMa was filled with the fill built in, for this reason, as LaMa's
    /// model isn't there: said once while the app is open.
    FilledWithBuiltIn(String),
    /// The user asked to undo the last change a file command made, or to redo it.
    Undo,
    Redo,
    /// It's done, and the browser shows the folder again.
    Close,
}

/// An edit to save as a JPEG.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveEdit {
    /// The photos edited, each saved as a JPEG of its own: the photo open, and while the whole
    /// shot is edited, after it the other formats of its name that can be shown.
    pub photos: Vec<PathBuf>,
    pub adjustments: Adjustments,
    /// What the viewer does once every JPEG is saved.
    pub then: Then,
    /// The edit panel of the edit, so a save that ends after it's gone, and another edit is
    /// open, counts for nothing.
    pub panel: EntityId,
}

impl SaveEdit {
    pub fn edit(&self) -> Edit {
        self.adjustments.edit()
    }
}

/// What the edit panel says about the commands, for the menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditAvailability {
    /// What the edit's Undo would take back, as `Undo Exposure`.
    pub undo: Option<&'static str>,
    pub redo: Option<&'static str>,
    /// The original shows in place of the edit.
    pub original: bool,
    /// The looks strip shows its looks, rather than only its bar.
    pub looks: bool,
    /// The edit changes the photo.
    pub changes: bool,
    /// Some setting isn't where it changes nothing.
    pub resettable: bool,
    /// The whole shot is edited, rather than the photo open alone.
    pub whole_shot: bool,
    /// The edit changes the photo's colors, which a look keeps.
    pub colors: bool,
    /// The crop tool is open.
    pub cropping: bool,
    /// The edit turns, mirrors or crops the photo.
    pub cropped: bool,
    /// The crop cuts part of the photo away.
    pub crop_cuts: bool,
    /// The Lasso is open.
    pub lasso: bool,
    /// The Brush is open.
    pub brush: bool,
    /// The Wand is open.
    pub wand: bool,
    /// Heal is open.
    pub heal: bool,
    /// A part of the photo is selected, to retouch.
    pub selection: bool,
}

/// What the viewer does once an edit is saved, or left without saving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// Goes on editing.
    KeepEditing,
    /// Leaves edit mode.
    StopEditing,
    /// Leaves edit mode, and closes the photo.
    Close,
}

/// The last edit left this session, which the edit panel's Previous applies again.
#[derive(Default)]
struct PreviousEdit(Option<Adjustments>);

impl Global for PreviousEdit {}

/// The patches the fills of Removes made, kept while the app is open, which the screen shows and
/// Save as JPEG and Copy take, rather than filling again.
#[derive(Default)]
struct SharedPatches(Arc<Patches>);

impl Global for SharedPatches {}

/// The patches the fills of Removes made, shared: see [`SharedPatches`].
pub fn patches(cx: &mut App) -> Arc<Patches> {
    cx.default_global::<SharedPatches>().0.clone()
}

/// The fills Removes are made with, which the screen, Save as JPEG and Copy share, so LaMa's model
/// is loaded once for all of them: the system's, as the browser sets them.
#[derive(Default)]
struct SharedEngines(Arc<Engines>);

impl Global for SharedEngines {}

/// The fills Removes are made with, shared: see [`SharedEngines`].
pub fn engines(cx: &mut App) -> Arc<Engines> {
    cx.default_global::<SharedEngines>().0.clone()
}

/// Makes `engines` the fills Removes are made with.
pub fn set_engines(engines: Arc<Engines>, cx: &mut App) {
    cx.set_global(SharedEngines(engines));
}

/// Whether LaMa's model is there to fill with, for what the menus say of it.
pub fn has_lama(cx: &App) -> bool {
    cx.try_global::<SharedEngines>()
        .is_some_and(|engines| engines.0.has_lama())
}

/// Whether the app has said a Remove that asked for LaMa was filled with the fill built in.
#[derive(Default)]
struct ToldFilledWithBuiltIn(bool);

impl Global for ToldFilledWithBuiltIn {}

/// A new Remove, made with the retouch tool `tool`, filling as its Fill with says.
fn new_remove(tool: Option<Tool>, cx: &App) -> Kind {
    Kind::Remove {
        seed: 1,
        engine: AppSettings::get(cx).fill_with.of(tool),
    }
}

/// What a picture of a photo is made to show of the edit: its colors, its vignette, its retouches,
/// and how it's turned and cropped.
#[derive(Debug, Clone, Copy, PartialEq)]
struct EditKey {
    /// The version of the colors it's graded with, or none when they change nothing.
    colors: Option<u64>,
    /// It has the vignette.
    vignette: bool,
    /// The version of the retouches made of it, or none without any.
    retouches: Option<u64>,
    /// With retouches, how many patches of fills had landed, and fills had ended with none:
    /// either since has it made again.
    patches: u64,
    geometry: Geometry,
}

impl EditKey {
    /// What the edit shows, once `patches` patches of its fills have landed, or its fills have
    /// ended with none.
    fn of(showing: &Showing, patches: u64) -> Self {
        Self {
            colors: showing.graded.then_some(showing.colors),
            vignette: showing.graded && showing.vignette,
            retouches: showing.retouches,
            patches: if showing.retouches.is_some() {
                patches
            } else {
                0
            },
            geometry: showing.geometry,
        }
    }

    /// The photo as it is in the frame the edit shows: what the original shows while the photo
    /// is edited, so the zoom stays.
    fn original(showing: &Showing) -> Self {
        Self {
            colors: None,
            vignette: false,
            retouches: None,
            patches: 0,
            geometry: showing.geometry,
        }
    }

    /// Whether a picture made for it differs from the photo as it is.
    fn changes(&self) -> bool {
        self.colors.is_some() || self.retouches.is_some() || !self.geometry.is_identity()
    }

    /// Whether it shows the edit's colors or retouches, rather than the photo's own pixels.
    fn shows_edit(&self) -> bool {
        self.colors.is_some() || self.retouches.is_some()
    }
}

/// A picture of a photo shown, as the edit shows it: graded, turned and cropped.
struct Edited {
    /// The photo it's of.
    photo: PathBuf,
    /// The picture it was made of, by its image's id, and that picture's longer side, which tells
    /// how sharp it is.
    source: ImageId,
    source_side: u32,
    /// What it shows.
    key: EditKey,
    /// The version of the edit it was made for, later for a later edit.
    version: u64,
    picture: Picture,
}

/// Which picture an edited picture is of: the photo, the picture's image and longer side, what
/// it shows and the edit's version, and whether it's what the edit shows, rather than the
/// original in its frame.
struct EditOf {
    photo: PathBuf,
    source: ImageId,
    source_side: u32,
    key: EditKey,
    version: u64,
    of_edit: bool,
}

/// A picture of a photo shown with its retouches made, whole and upright, before it's turned,
/// cropped and graded: kept, so a change of its colors or frame grades it again without making
/// them again.
struct Retouched {
    /// The photo it's of, and the picture it was made of, by its image's id.
    photo: PathBuf,
    source: ImageId,
    /// What the retouches made of it make of the photo ([`retouch::made_by`]), and how many
    /// patches of fills had landed then, and fills had ended with none.
    retouches: u64,
    patches: u64,
    picture: Picture,
}

/// A picture of the selection over a photo shown: its area filled with the accent, within the
/// rectangle it lies in, turned as the photo is, for the selection as it was, with its feather.
struct SelectionPicture {
    photo: PathBuf,
    /// The selection's version, its feather and its color, and the photo's turn.
    version: u64,
    feather: f32,
    color: [u8; 4],
    turn: Turn,
    image: Arc<RenderImage>,
    /// The rectangle it lies in, upright, as parts of the photo's width and height: left, top,
    /// right and bottom.
    upright: [f32; 4],
}

/// A picture of a retouch's area over a photo shown, in white: with `tinted`, all of it, its
/// edge outlined, for the layer the pointer is on; otherwise what the wand picked of it alone,
/// for the retouch picked in the panel or an area waiting for its fill, whose lassos' and
/// strokes' lines show where they are, while the wand's picks have none.
struct Veil {
    photo: PathBuf,
    retouch: u64,
    tinted: bool,
    /// The area's shapes and the photo's turn it was made for.
    shapes: Vec<(Op, Shape)>,
    turn: Turn,
    image: Arc<RenderImage>,
    /// The rectangle it lies in, upright, as parts of the photo's width and height: left, top,
    /// right and bottom.
    upright: [f32; 4],
}

/// The picture of a photo the wand picks from: the whole photo, upright, at most
/// [`retouch::WAND_MOST`] long, with the retouches that change pixels made of it; `None` if it
/// couldn't be made, which isn't tried again for the same retouches but for a click.
struct WandSource {
    photo: PathBuf,
    /// What the retouches make of the photo ([`retouch::made_by`]), and how many patches of
    /// fills had landed then, and fills had ended with none.
    retouches: u64,
    patches: u64,
    picture: Option<Arc<image::RgbaImage>>,
}

/// A click of the wand waiting for what it picks: the photo it's over, the point of the upright
/// photo, as parts of its width and height, what it does to the selection, and the wand's
/// Tolerance and Contiguous then.
struct WandClick {
    photo: PathBuf,
    at: [f32; 2],
    making: Making,
    tolerance: f32,
    contiguous: bool,
}

/// What the wand does in the background: picks what a click picks, or makes ahead the picture
/// to pick from.
struct Wanding {
    picking: bool,
    _task: Task<()>,
}

/// What a picture's retouches are made with, in the background: those that change pixels, what
/// they make of the photo ([`retouch::made_by`]), the photo's full size and its file, the patches
/// kept, the patch each Remove whose own hasn't landed showed last ([`Editing::last_landed`]),
/// and the picture made of the same picture with them before, if one is kept.
struct Retouching {
    retouches: Vec<Retouch>,
    made_by: u64,
    full: (u32, u32),
    photo: PhotoKey,
    patches: Arc<Patches>,
    landed: HashMap<u64, u64>,
    made: Option<Picture>,
}

/// Where a photo is drawn while the crop is chosen, whole and turned, in the window, with the size
/// of that frame in pixels and the photo's upright size.
struct CropFrame {
    photo: Bounds<Pixels>,
    frame: (u32, u32),
    whole: (u32, u32),
}

/// A drag of the crop, while the crop tool is open.
struct CropDrag {
    /// What the press took.
    grip: Grip,
    /// The photo whose crop it is, side by side one of several, all cropped alike.
    photo: PathBuf,
    /// The crop as the press found it, in pixels of the frame it's chosen in.
    start: crop::Rect,
    /// Where the press was, in the frame's pixels.
    from: (f64, f64),
    /// Where the pointer was pressed, in the window: a drag outside starts once it goes further
    /// than [`DRAW_AFTER`].
    pressed_at: Point<Pixels>,
    /// It's under way: the pointer went far enough.
    moving: bool,
}

/// Edit mode, while it's on.
struct Editing {
    panel: Entity<EditPanel>,
    /// The looks strip, under the photo.
    strip: Entity<LooksStrip>,
    /// The looks' thumbnails, which the strip and the panel draw.
    thumbnails: Entity<LookThumbnails>,
    /// The name of the look the photo shows while the pointer rests on its tile, which the
    /// photo's top says.
    previewing: Option<SharedString>,
    /// The whole shot is edited, every format of the name side by side, rather than the photo
    /// open alone.
    shot: bool,
    /// Whether side by side was on as editing began: it's so again once editing ends.
    side_by_side: bool,
    /// The pictures of the photos shown as the edit shows them, the newest of each.
    edited: Vec<Edited>,
    /// The pictures of the photos shown with their retouches made, the newest of each.
    retouched: Vec<Retouched>,
    /// What the file of each photo shown is, by its path, once looked at, which its fills' patches
    /// are kept by: none if it couldn't be.
    files: Vec<(PathBuf, Option<PhotoKey>)>,
    /// Looks at the files of photos shown whose files aren't known yet.
    looking: Option<Task<()>>,
    /// The fills of Removes under way, one at a time for each photo shown.
    fills: Vec<Fill>,
    /// The fills that ran to their end, by photo and what they make of it, which aren't asked for
    /// again: those that filled nothing, as their areas cover none of the photo or it couldn't be
    /// read, and those that filled, even once their patches have gone from the shared patches
    /// past their budget, which would otherwise fill them one after the other for ever.
    finished: Vec<(PathBuf, u64)>,
    /// The patch each Remove of each photo shown last showed whole, every part of its hole at the
    /// full size, by photo and the Remove's number, as what made the photo then: it shows under
    /// the Remove's own until every part of that shows, so a Remove changed, or one under it that
    /// it reads, doesn't show what it took out meanwhile.
    landed: HashMap<PathBuf, HashMap<u64, u64>>,
    /// Steps the shimmer over the areas waiting for their fills, while any is, and how far it's
    /// gone.
    shimmering: Option<Task<()>>,
    shimmer: u32,
    /// What the retouch tools have selected, and the lasso being drawn.
    selection: Selection,
    /// The photo the lasso being drawn is drawn over, and the one the last lasso closed was,
    /// which the action bar shows beside.
    lasso_on: Option<PathBuf>,
    selected_on: Option<PathBuf>,
    /// The pictures of the selection drawn over each photo shown.
    selection_pictures: Vec<SelectionPicture>,
    /// The pictures of the areas of the layer or retouch the pointer is on, and of what the wand
    /// picked of the retouch picked and of the areas waiting for their fills, over each photo
    /// shown.
    veils: Vec<Veil>,
    /// The wand's clicks waiting for what they pick, in turn, what it does in the background, one
    /// thing at a time, and the pictures it picks from, one for each photo shown it was clicked
    /// on, or made ahead for.
    wand_clicks: VecDeque<WandClick>,
    wanding: Option<Wanding>,
    wand_sources: Vec<WandSource>,
    /// The layer or retouch the pointer is on in the panel's list, the retouch whose pin over the
    /// photo it's on, and the one picked while it's on Add to or Take from of the action bar,
    /// whose areas are tinted over the photo.
    hovered: Option<AreaOf>,
    pin_hovered: Option<u64>,
    bar_hovered: Option<u64>,
    /// How large the action bar was drawn, in logical pixels, to keep it inside the pane.
    bar_size: Option<(f64, f64)>,
    /// The picture being made: of which picture, for which version of the edit.
    grading: Option<(ImageId, u64, Task<()>)>,
    /// The edit's colors as last worked out, for their version, to grade more pictures with.
    worked_out: Option<(Option<u64>, Option<u64>, Arc<Grading>)>,
    /// The crop being dragged, while the crop tool is open.
    crop_drag: Option<CropDrag>,
    /// Waits for the edit to keep still before the picture zoomed in past Fit is graded.
    settle: Option<Task<()>>,
    settled: bool,
    /// What the panel last said of the edit.
    seen: Seen,
    /// The picture the panel's histogram was counted from, by its image's id, with the edit's
    /// version it was graded for, or `None` for the picture as it is.
    histogram_of: Option<(ImageId, Option<u64>)>,
    /// Counts the histogram of the photo open's fitted picture as it is, while the edit changes
    /// nothing.
    counting: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Editing {
    /// The retouches whose areas are tinted over the photo, by their numbers: those of the layer
    /// or the retouch the pointer is on in the panel's list, the retouch whose pin it's on, or the
    /// one picked while it's on Add to or Take from; none while the crop is chosen.
    fn tinted(&self, state: &edit::EditState) -> Vec<u64> {
        if self.seen.cropping {
            return Vec::new();
        }
        let retouching = self.seen.retouching.is_some();
        let on_pin = self.pin_hovered.filter(|_| retouching).map(AreaOf::Retouch);
        let on_bar = self
            .bar_hovered
            .filter(|_| retouching && !self.selection.is_empty())
            .map(AreaOf::Retouch);
        self.hovered
            .or(on_pin)
            .or(on_bar)
            .map_or_else(Vec::new, |of| state.retouches_of(of))
    }

    /// What the file of the photo at `path` is, once it's been looked at, if it could be.
    fn file_of(&self, path: &Path) -> Option<PhotoKey> {
        self.files
            .iter()
            .find(|(photo, _)| photo == path)
            .and_then(|(_, file)| file.clone())
    }

    /// The patch each Remove of `retouches` of the photo at `path` last showed whole, by the
    /// Remove's number, as what made the photo then, for [`retouch::apply_scaled`] to show under
    /// its own until every part of that shows; not for one whose own fill, `made` as
    /// [`retouch::chain`] gives it, has ended, as with nothing to fill.
    fn last_landed(&self, path: &Path, retouches: &[Retouch], made: &[u64]) -> HashMap<u64, u64> {
        let Some(landed) = self.landed.get(path) else {
            return HashMap::new();
        };
        let ended = |made: u64| {
            self.finished
                .iter()
                .any(|(photo, filled)| photo == path && *filled == made)
        };
        retouches
            .iter()
            .zip(made)
            .filter(|&(_, &made)| !ended(made))
            .filter_map(|(retouch, _)| Some((retouch.id, *landed.get(&retouch.id)?)))
            .collect()
    }

    /// Drops what's selected, the lasso being drawn, and the wand's clicks waiting, with what one
    /// is picking. Says whether anything was selected or being drawn.
    fn drop_selection(&mut self) -> bool {
        self.lasso_on = None;
        // The action bar goes with it.
        self.bar_hovered = None;
        self.wand_clicks.clear();
        if self.wanding.as_ref().is_some_and(|wanding| wanding.picking) {
            self.wanding = None;
        }
        self.selection.clear()
    }
}

/// What the edit panel last said of the edit, for drawing the photo.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    version: u64,
    /// The original shows in place of the edit, in the edit's frame.
    original: bool,
    /// What the edit shows: the edit, or a look tried in its place, or the photo whole while the
    /// crop is chosen. While the original shows, still the edit's, which the frame is.
    showing: Showing,
    /// The crop tool is open.
    cropping: bool,
    /// The retouch tool open, if one is.
    retouching: Option<Tool>,
    /// How many patches of fills have landed while editing, and fills have ended with none, as
    /// either changes what the photo shows.
    patches: u64,
}

impl Seen {
    /// What the edit panel says of the edit in `state`, `patches` patches of its fills landed or
    /// fills ended with none.
    fn of(state: &edit::EditState, patches: u64) -> Self {
        Self {
            version: state.version(),
            original: state.shows_original(),
            showing: state.showing(),
            cropping: state.is_cropping(),
            retouching: state.retouch_tool(),
            patches,
        }
    }

    /// Whether the photo shows otherwise than as it is: as the edit shows it, or while the
    /// original shows, in a frame the edit turns or crops.
    fn changes(&self) -> bool {
        self.key().changes()
    }

    /// What a picture made of the photo shows now: what the edit shows, or while the original
    /// shows, the photo as it is in the edit's frame.
    fn key(&self) -> EditKey {
        if self.original {
            EditKey::original(&self.showing)
        } else {
            self.edit_key()
        }
    }

    /// What the edit shows, the original shown or not: its pictures are made and kept while the
    /// original shows, to show again at once.
    fn edit_key(&self) -> EditKey {
        EditKey::of(&self.showing, self.patches)
    }

    /// Whether the edit changes the photo at all.
    fn edits(&self) -> bool {
        self.showing.changes()
    }
}

/// What the commands can do right now, which the browser knows, for the right-click menu.
pub type AvailabilityOf = Rc<dyn Fn(&App) -> Availability>;

/// A picture as a frame draws it: where in the pane, and the cell whose edges cut it off.
#[derive(Clone)]
struct PlacedPicture {
    /// The photo it's of.
    photo: PathBuf,
    image: Arc<RenderImage>,
    bounds: ImageBounds,
    cell: Cell,
}

/// What a frame of the picture pane draws: the pictures, and while the crop tool is open, the crop
/// over them, with the hitboxes that give the pointer its shape over each part, or its shape while
/// the crop is dragged; while a retouch tool is open, the selection, in the accent.
struct Drawing {
    pictures: Vec<PlacedPicture>,
    crops: Vec<CropOverlay>,
    hitboxes: Vec<(Hitbox, CursorStyle)>,
    dragging: Option<CursorStyle>,
    retouch: Vec<RetouchOverlay>,
    accent: Hsla,
}

/// The photos shown before a step, kept on screen where they were until the next ones have
/// pictures.
#[derive(Clone)]
struct Stale {
    pictures: Vec<PlacedPicture>,
    /// The names in the cells' corners, side by side.
    names: Vec<(Cell, SharedString)>,
}

/// A photo shown, or one next to those shown with what's been made of it ahead of a step there or
/// kept from the step away from it. A photo that isn't shown keeps only its size and the picture
/// Fit draws, which have no copy on the GPU.
struct Photo {
    path: PathBuf,
    /// Its upright size, once read.
    dimensions: Option<(u32, u32)>,
    /// The quick picture, or one fitted to its cell: what Fit draws.
    fitted: Option<Picture>,
    /// The photo at its full size, made once it's zoomed in past Fit.
    full: Option<Picture>,
    /// The full picture shrunk to the zoom, for below 50%.
    scaled: Option<Picture>,
    /// The last load that finished for it, so a picture that came out smaller than asked for
    /// isn't asked for again and again.
    loaded: Option<Wanted>,
    /// Why it can't be shown.
    error: Option<SharedString>,
}

impl Photo {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            dimensions: None,
            fitted: None,
            full: None,
            scaled: None,
            loaded: None,
            error: None,
        }
    }

    fn have(&self) -> Have {
        let side = |picture: &Option<Picture>| picture.as_ref().map(|picture| picture.side);
        Have {
            fitted: side(&self.fitted),
            full: side(&self.full),
            scaled: side(&self.scaled),
        }
    }

    fn has_picture(&self) -> bool {
        self.fitted.is_some() || self.full.is_some() || self.scaled.is_some()
    }

    /// Whether its cell is ready: it has a picture, or says why it can't.
    fn settled(&self) -> bool {
        self.has_picture() || self.error.is_some()
    }

    /// What's kept of it once it's no longer shown: what Fit draws of it.
    fn set_aside(self) -> Self {
        Self {
            full: None,
            scaled: None,
            loaded: self
                .loaded
                .filter(|loaded| matches!(loaded, Wanted::First | Wanted::Fitted(_))),
            ..self
        }
    }

    /// Takes what a load made for it while it's next to the photos shown. Only what Fit draws is
    /// kept: a full picture, or a copy of one, made while it was shown, is let go.
    fn take_ahead(&mut self, wanted: Wanted, made: Result<Made, SharedString>) {
        match (wanted, made) {
            (Wanted::First, Ok(Made::First(first))) => {
                self.loaded = Some(wanted);
                if first.size.0 == 0 || first.size.1 == 0 {
                    self.error = Some("the photo has no size".into());
                    return;
                }
                self.dimensions = Some(first.size);
                if let Some(picture) = first.picture {
                    self.fitted = Some(picture);
                }
            }
            (Wanted::Fitted(_), Ok(Made::Picture(picture))) => {
                self.loaded = Some(wanted);
                self.fitted = Some(picture);
            }
            (Wanted::First, Err(error)) => {
                self.loaded = Some(wanted);
                self.error = Some(error);
            }
            // A picture it has stays: better than nothing.
            (Wanted::Fitted(_), Err(error)) => {
                self.loaded = Some(wanted);
                if self.fitted.is_none() {
                    self.error = Some(error);
                }
            }
            _ => {}
        }
    }
}

/// What a load made: a photo's size with its quick picture, or a picture of it.
enum Made {
    First(First),
    Picture(Picture),
}

/// A picture being made in the background, and for which photo. Dropping it drops the result, but
/// a decode under way runs to its end.
struct Load {
    path: PathBuf,
    wanted: Wanted,
    _task: Task<()>,
}

pub struct Viewer {
    state: ViewerState,
    focus_handle: FocusHandle,
    /// The photos shown, in the order of their cells: the one open alone, or side by side with
    /// the others of its name.
    shown: Vec<Photo>,
    stale: Option<Stale>,
    /// The pictures the last frame drew, the only ones with copies on the GPU.
    drawn: Vec<Arc<RenderImage>>,
    /// Where the last frame drew them: a photo whose frame changed shape, as when its crop is
    /// applied, stays so until a picture of the new frame is made.
    last_drawing: Vec<PlacedPicture>,
    /// Pictures let go of that may have copies on the GPU, as the edit panel's thumbnails, which
    /// go as the next frame is drawn.
    retired: Vec<Arc<RenderImage>>,
    /// The photos before and after those shown, with what's been made of them.
    neighbors: Vec<Photo>,
    /// The pictures being made, for the photos shown and their neighbors. A load for a photo
    /// stepped past is kept until it's done, its result dropped, and holds back making pictures
    /// ahead.
    loads: Vec<Load>,
    /// Waits until "Loading…" may show; replacing it starts the wait over.
    loading_notice: Option<Task<()>>,
    show_loading: bool,
    /// Waits for the pane to keep its size before a picture is made for it.
    resize_settle: Option<Task<()>>,
    /// Waits for the zoom to keep still before a copy is made at its level.
    zoom_settle: Option<Task<()>>,
    zoom_settled: bool,
    /// Waits for stepping to stop, after it passed photos by before they showed. Nothing is
    /// loaded meanwhile.
    step_settle: Option<Task<()>>,
    /// When the last step was, or the last format switched to.
    last_step: Option<Instant>,
    /// After a format switched to zoomed in, what's on screen stays until the photo has a
    /// picture as sharp as the zoom needs, not one made ahead to fit: the switch is to compare.
    wait_for_sharp: bool,
    /// Which way stepping went last, Previous or Next: that neighbor's picture is made first.
    heading: Step,
    /// Where the pane is in the window, and the display's scale, as last drawn.
    pane: Option<(Bounds<Pixels>, f32)>,
    /// The largest quick picture worth having: the pane's longer side, in screen pixels.
    preview_cap: u32,
    /// Where the pointer last was, while the picture is dragged, and the button dragging it: the
    /// left, or the middle while a retouch tool is open.
    drag: Option<Point<Pixels>>,
    drag_button: MouseButton,
    /// Space is held: a drag pans, while a retouch tool is open.
    space: bool,
    /// Where the pointer is in the window, while a brush is open, which follows it.
    pointer: Option<Point<Pixels>>,
    /// The photo under the pointer when it last pressed the right button, which its menu's file
    /// commands act on.
    menu_photo: Option<PathBuf>,
    /// What the right-click menu can offer, as the browser says.
    availability: Option<AvailabilityOf>,
    /// The browser's job under way, which the status bar shows.
    job: Option<Job>,
    /// Edit mode, while it's on.
    editing: Option<Editing>,
    /// Every load started, with the photo it was for, for a test.
    #[cfg(test)]
    started: Vec<(PathBuf, Wanted)>,
    /// Every picture each frame drew, for a test of what showed on the way.
    #[cfg(test)]
    drawn_log: Vec<ImageId>,
}

impl EventEmitter<ViewerEvent> for Viewer {}

impl Viewer {
    /// Shows the photo `state` has open, with the others of its name if it's side by side. Until
    /// the pane is measured, quick pictures are made at most `preview_cap` pixels on their longer
    /// side: the window's, in screen pixels.
    pub fn new(state: ViewerState, preview_cap: u32, cx: &mut Context<Self>) -> Self {
        let mut viewer = Self {
            state,
            focus_handle: cx.focus_handle(),
            shown: Vec::new(),
            stale: None,
            drawn: Vec::new(),
            last_drawing: Vec::new(),
            retired: Vec::new(),
            neighbors: Vec::new(),
            loads: Vec::new(),
            loading_notice: None,
            show_loading: false,
            resize_settle: None,
            zoom_settle: None,
            zoom_settled: true,
            step_settle: None,
            last_step: None,
            wait_for_sharp: false,
            heading: Step::Next,
            pane: None,
            preview_cap: preview_cap.max(1),
            drag: None,
            drag_button: MouseButton::Left,
            space: false,
            pointer: None,
            menu_photo: None,
            availability: None,
            job: None,
            editing: None,
            #[cfg(test)]
            started: Vec::new(),
            #[cfg(test)]
            drawn_log: Vec::new(),
        };
        viewer.sync_shown();
        viewer.start_loading_notice(cx);
        viewer.update_loading(cx);
        viewer
    }

    /// Gives the right-click menu what it can offer, as `availability` says.
    pub fn with_availability(mut self, availability: AvailabilityOf) -> Self {
        self.availability = Some(availability);
        self
    }

    /// Shows the browser's job under way, if there's one, in the status bar.
    pub fn with_job(mut self, job: Option<Job>) -> Self {
        self.job = job;
        self
    }

    /// Shows the browser's job as it is now, or none once it's done.
    pub fn set_job(&mut self, job: Option<Job>, cx: &mut Context<Self>) {
        if self.job != job {
            let busy = job.is_some();
            self.job = job;
            if let Some(editing) = &self.editing {
                editing
                    .panel
                    .update(cx, |panel, cx| panel.set_busy(busy, cx));
            }
            cx.notify();
        }
    }

    /// Whether `step` goes to another photo. Stepping waits while editing.
    pub fn can_step(&self, step: Step) -> bool {
        !self.is_editing() && self.state.destination(step).is_some()
    }

    /// Whether Zoom In goes further. The crop is chosen at Fit.
    pub fn can_zoom_in(&self) -> bool {
        !self.is_cropping() && self.state.can_zoom_in()
    }

    pub fn can_zoom_out(&self) -> bool {
        !self.is_cropping() && self.state.can_zoom_out()
    }

    /// Whether the crop tool is open.
    pub fn is_cropping(&self) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|editing| editing.seen.cropping)
    }

    /// Whether the photo is fitted to the pane.
    pub fn is_fitted(&self) -> bool {
        self.state.zoom() == Zoom::Fit
    }

    pub fn is_actual_size(&self) -> bool {
        self.state.is_actual_size()
    }

    /// Whether the photo is shown with the others of its name.
    pub fn is_side_by_side(&self) -> bool {
        self.state.is_side_by_side()
    }

    /// Whether Step by Shot is on: the photo alone steps from one name to the next, and so it
    /// does once side by side is off.
    pub fn is_by_shot(&self) -> bool {
        self.state.is_by_shot()
    }

    /// The format a step to a name opens, where the name has a photo in it.
    pub fn kept_format(&self) -> Option<KeptFormat> {
        self.state.kept_format().cloned()
    }

    /// Whether the photos shown are still in the folder, for the file commands. Those that change
    /// them wait while editing: see [`Availability::editing`].
    pub fn can_delete(&self) -> bool {
        self.state.position().is_some()
    }

    /// Whether the photo open can be edited: it's still in the folder, and it can be shown.
    pub fn can_edit(&self) -> bool {
        self.can_delete()
            && self
                .shown
                .iter()
                .find(|photo| photo.path == self.state.path())
                .is_some_and(|photo| photo.error.is_none())
    }

    /// Whether the edit panel is open.
    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    /// What the edit panel says about the commands, while it's open: the edit's Undo and Redo,
    /// whether the original shows, and whether the edit changes anything or can be reset.
    pub fn edit_availability(&self, cx: &App) -> Option<EditAvailability> {
        let editing = self.editing.as_ref()?;
        let state = editing.panel.read(cx).state();
        Some(EditAvailability {
            undo: state.undo_label(),
            redo: state.redo_label(),
            original: state.shows_original(),
            looks: LooksStrip::is_open(cx),
            changes: state.changes_anything(),
            resettable: *state.adjustments() != Adjustments::default(),
            whole_shot: editing.shot,
            colors: state.changes_colors(),
            cropping: state.is_cropping(),
            cropped: !state.geometry().is_identity(),
            crop_cuts: !state.geometry().crop.is_whole(),
            lasso: state.retouch_tool() == Some(Tool::Lasso),
            brush: state.retouch_tool() == Some(Tool::Brush),
            wand: state.retouch_tool() == Some(Tool::Wand),
            heal: state.retouch_tool() == Some(Tool::Heal),
            selection: !editing.selection.is_empty(),
        })
    }

    /// Asks to delete the photo open, or side by side or stepping by shot, the photos of its name.
    fn delete_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.act(FileAction::Delete, None, window, cx);
    }

    /// Asks the browser for a file command: on the photo `target` names, which is one of those
    /// shown, or on the photo open, for a command that takes one photo, and for the others, as
    /// Delete, on the photo open, or side by side or stepping by shot, on every photo of its name.
    fn act(
        &mut self,
        action: FileAction,
        target: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_delete() {
            return;
        }
        match action {
            // While editing, a copy is of the edit, as a JPEG, once it changes the photo: of the
            // photo the menu was opened on, or else the photo open.
            FileAction::Copy | FileAction::CopyAsJpeg
                if self.copy_edit(target.as_deref(), window, cx) =>
            {
                return;
            }
            // The photo being edited stays where it is, under its name.
            FileAction::Rename | FileAction::MoveTo | FileAction::CopyTo | FileAction::Delete
                if self.editing.is_some() =>
            {
                return;
            }
            _ => {}
        }
        let shot: Vec<PathBuf> = self
            .state
            .whole_shot()
            .into_iter()
            .map(Path::to_path_buf)
            .collect();
        let one = target
            .filter(|target| shot.contains(target))
            .unwrap_or_else(|| self.state.path().to_path_buf());
        let paths = match action {
            FileAction::Copy
            | FileAction::CopyAsJpeg
            | FileAction::Rename
            | FileAction::ShowProperties
            | FileAction::ShowPhotoDetails => vec![one],
            FileAction::CopyPath
            | FileAction::MoveTo
            | FileAction::CopyTo
            | FileAction::Delete
            | FileAction::ShowInExplorer => shot,
        };
        match action {
            FileAction::Delete => cx.emit(ViewerEvent::Delete(paths)),
            action => cx.emit(ViewerEvent::Act(action, paths)),
        }
    }

    /// The photo under a point of the window, for the right-click menu.
    fn photo_at(&self, position: Point<Pixels>) -> Option<PathBuf> {
        let (pane, _) = self.pane?;
        let at = position - pane.origin;
        self.state
            .photo_at(at.x.as_f32(), at.y.as_f32())
            .map(Path::to_path_buf)
    }

    /// The right-click menu, with `availability` as the browser gives it: the file commands, for
    /// the photo under the pointer, then the view, and Edit Photo and Edit Whole Shot for the
    /// photo under the pointer too.
    fn context_menu(
        &mut self,
        menu: PopupMenu,
        availability: Availability,
        cx: &mut Context<Self>,
    ) -> PopupMenu {
        let target = self.menu_photo.take();
        let viewer = cx.weak_entity();
        commands::context_menu(ContextMenu::Viewer, &availability)
            .into_iter()
            .fold(menu, |menu, item| match item {
                ContextItem::Separator => menu.separator(),
                ContextItem::Command {
                    label,
                    action,
                    disabled,
                    checked,
                } => {
                    let any = action.as_any();
                    let edit = (any.is::<EditPhoto>() || any.is::<EditWholeShot>())
                        .then(|| any.is::<EditWholeShot>());
                    let crop = any.is::<CropPhoto>();
                    match (FileAction::of(action.as_ref()), edit, checked) {
                        // Crop opens the tool on the photo under the pointer.
                        (None, None, checked) if crop => {
                            let (viewer, target) = (viewer.clone(), target.clone());
                            menu.item(
                                PopupMenuItem::new(label)
                                    .action(action)
                                    .checked(checked.unwrap_or(false))
                                    .disabled(disabled)
                                    .on_click(move |_, window, cx| {
                                        let _ = viewer.update(cx, |viewer, cx| {
                                            viewer.crop_command(target.clone(), window, cx);
                                        });
                                    }),
                            )
                        }
                        // The action stays with the item for its key; the click does the rest.
                        (Some(file_action), _, _) => {
                            let (viewer, target) = (viewer.clone(), target.clone());
                            menu.item(
                                PopupMenuItem::new(label)
                                    .action(action)
                                    .disabled(disabled)
                                    .on_click(move |_, window, cx| {
                                        let _ = viewer.update(cx, |viewer, cx| {
                                            viewer.act(file_action, target.clone(), window, cx);
                                        });
                                    }),
                            )
                        }
                        (None, Some(shot), checked) => {
                            let (viewer, target) = (viewer.clone(), target.clone());
                            menu.item(
                                PopupMenuItem::new(label)
                                    .action(action)
                                    .checked(checked.unwrap_or(false))
                                    .disabled(disabled)
                                    .on_click(move |_, window, cx| {
                                        let _ = viewer.update(cx, |viewer, cx| {
                                            viewer.edit_command(shot, target.clone(), window, cx);
                                        });
                                    }),
                            )
                        }
                        (None, None, Some(checked)) => {
                            menu.menu_with_check_and_disabled(label, checked, action, disabled)
                        }
                        (None, None, None) => menu.menu_with_disabled(label, action, disabled),
                    }
                }
            })
    }

    /// Takes photos renamed, given as their old paths with their new ones, and the folder's
    /// entries with their new names. The photo open stays on screen as it was, under its new name.
    pub fn renamed(
        &mut self,
        renamed: &[(PathBuf, PathBuf)],
        entries: &[Entry],
        cx: &mut Context<Self>,
    ) {
        self.state.rename(renamed);
        let new_path = |path: &Path| {
            renamed
                .iter()
                .find(|(old, _)| old == path)
                .map(|(_, new)| new.clone())
        };
        for photo in self.shown.iter_mut().chain(&mut self.neighbors) {
            if let Some(new) = new_path(&photo.path) {
                photo.path = new;
            }
        }
        for load in &mut self.loads {
            if let Some(new) = new_path(&load.path) {
                load.path = new;
            }
        }
        self.update_entries(entries, cx);
    }

    /// Takes the folder's entries again, as listed after a refresh. The photo stays while it's
    /// listed. If it went away, as when the card it's on is taken out, another of its name takes
    /// its place, side by side or stepping by shot. Without one, the viewer says so, and stepping
    /// goes on from its place.
    pub fn update_entries(&mut self, entries: &[Entry], cx: &mut Context<Self>) {
        let was_listed = self.state.position().is_some();
        let was_open = self.state.path().to_path_buf();
        // Read before the state lets go of the photo's size, which places its picture.
        let on_screen = self.on_screen();
        self.state.update_entries(entries);
        let listed = self.state.position().is_some();
        if was_listed && !listed {
            let gone: Vec<PathBuf> = self.shown.iter().map(|photo| photo.path.clone()).collect();
            self.loads.retain(|load| !gone.contains(&load.path));
            self.resize_settle = None;
            self.zoom_settle = None;
            self.drag = None;
            self.stale = None;
        }
        let replaced = listed && self.state.path() != was_open;
        // A photo may have joined those shown, as a JPEG made of them, or left them. Back
        // again, as when the card is put back in, the photo loads from the start.
        self.sync_shown();
        // Shown alone, the photo that takes the place of the one open wasn't shown: what was on
        // screen stays there until it has a picture, as through a step.
        if replaced && !self.state.is_side_by_side() && !self.shown.iter().all(Photo::settled) {
            self.stale = on_screen;
            self.wait_for_sharp = false;
        }
        // The photos next to it may be others now, as after sorting.
        self.keep_neighbors();
        self.prune();
        self.await_pictures(cx);
        self.update_loading(cx);
        // Another of its name took the place of the photo open: the browser selects it.
        if replaced {
            cx.emit(ViewerEvent::Showing(self.state.path().to_path_buf()));
        }
        cx.notify();
    }

    /// Takes the folder's entries once photos were deleted from it. Side by side or stepping by
    /// shot, a photo of the name that's left takes the place of the one open, as when another
    /// leaves it. Otherwise, once the photos shown are gone, the next photo shows, or the previous
    /// one past the last, and the viewer closes when no photo is left.
    pub fn deleted(&mut self, entries: &[Entry], cx: &mut Context<Self>) {
        let was_listed = self.state.position().is_some();
        self.update_entries(entries, cx);
        if !was_listed || self.state.position().is_some() {
            return;
        }
        // There's nothing left to edit.
        self.drop_editing(cx);
        // A step of its own, not one that passes photos by, however soon after the last.
        self.last_step = None;
        if self.can_step(Step::Next) {
            self.go(Step::Next, cx);
        } else if self.can_step(Step::Previous) {
            self.go(Step::Previous, cx);
        } else {
            cx.emit(ViewerEvent::Close);
        }
    }

    /// Frees the copies of the pictures on the GPU, as the viewer closes. An edit still open is
    /// kept for Previous.
    pub fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_editing(cx);
        self.loads.clear();
        self.shown.clear();
        self.neighbors.clear();
        self.stale = None;
        self.last_drawing.clear();
        self.resize_settle = None;
        self.zoom_settle = None;
        self.step_settle = None;
        self.loading_notice = None;
        for image in self.drawn.drain(..).chain(self.retired.drain(..)) {
            let _ = window.drop_image(image);
        }
    }

    /// Steps as a key asks. While editing, the key goes on to the edit panel, where an arrow
    /// moves the slider that has the keyboard.
    fn step_by_key(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            cx.propagate();
        } else {
            self.go(step, cx);
        }
    }

    /// Moves on to another photo, unless `step` leads nowhere, or the photo is being edited.
    /// What's on screen stays until the next photos have pictures, which they have at once if
    /// they were made ahead. The photos left are kept as neighbors, for a step back.
    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            return;
        }
        let on_screen = self.on_screen();
        if !self.state.step(step) {
            return;
        }
        self.heading = match step {
            Step::Previous | Step::First => Step::Previous,
            Step::Next | Step::Last => Step::Next,
        };
        self.moved_on(on_screen, false, cx);
    }

    /// Shows `path`, another format of the shot open, in place of the photo open, stepping by
    /// shot alone, as the format menu and Up and Down do: at the same zoom, with the same part of
    /// the shot in view, and later steps open its format; the browser selects it, as after a
    /// step. What's on screen stays until it has a picture, zoomed in one as sharp as the zoom
    /// needs, as a switch there is to compare them. The photo left is kept, to switch back to.
    fn open_format(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            return;
        }
        let on_screen = self.on_screen();
        if self.state.open_format(path) {
            // Zoomed in, or switched again before the last one's size was read, it's drawn
            // where the photo was, once it has a picture as sharp as that needs.
            let zoomed = self.state.keeps_view();
            self.moved_on(on_screen, zoomed, cx);
        }
    }

    /// Shows the next format of the shot, or the one before, going round, as Next Format and
    /// Previous Format do, stepping by shot alone. Otherwise, and while editing, the key goes on,
    /// as to the slider that has the keyboard.
    fn switch_format(&mut self, forward: bool, cx: &mut Context<Self>) {
        match self.state.other_format(forward).map(Path::to_path_buf) {
            Some(path) if self.editing.is_none() => self.open_format(&path, cx),
            _ => cx.propagate(),
        }
    }

    /// Shows the format picked from the format menu, leaving the keyboard with the viewer.
    fn format_from_menu(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.open_format(path, cx);
        window.focus(&self.focus_handle, cx);
    }

    /// Shows the photos the state shows after a step or a format switched to, with
    /// `on_screen` kept there until they have pictures, or with `wait_for_sharp`, pictures as
    /// sharp as the zoom needs. They take what was made of them ahead, and the photos left are
    /// kept as neighbors, for a step back.
    fn moved_on(&mut self, on_screen: Option<Stale>, wait_for_sharp: bool, cx: &mut Context<Self>) {
        // A step soon after the last passes photos by, as a held key does: what's passed isn't
        // decoded, only the photos stepping stops on.
        let now = cx.background_executor().now();
        let passing = self
            .last_step
            .is_some_and(|last| now.saturating_duration_since(last) < STEP_SETTLE_DELAY);
        self.last_step = Some(now);

        let left: Vec<Photo> = mem::take(&mut self.shown)
            .into_iter()
            .map(Photo::set_aside)
            .collect();
        self.stale = on_screen;
        self.wait_for_sharp = wait_for_sharp;
        self.resize_settle = None;
        self.zoom_settle = None;
        self.zoom_settled = true;
        self.drag = None;
        self.start_loading_notice(cx);

        // The photos stepped to take what was made of them ahead, before the others next to
        // them are let go.
        self.sync_shown();
        for photo in left {
            self.neighbors
                .retain(|neighbor| neighbor.path != photo.path);
            self.neighbors.push(photo);
        }
        self.keep_neighbors();
        self.check_arrived();

        self.step_settle = passing.then(|| Self::settle_stepping(cx));
        self.update_loading(cx);
        cx.emit(ViewerEvent::Showing(self.state.path().to_path_buf()));
        cx.notify();
    }

    /// Makes the photos shown those the state shows, in its order. Each keeps what it has, or
    /// takes what was made of it as a neighbor; those no longer shown are let go.
    fn sync_shown(&mut self) {
        let paths: Vec<PathBuf> = self
            .state
            .shot()
            .into_iter()
            .map(Path::to_path_buf)
            .collect();
        let mut before = mem::take(&mut self.shown);
        for path in paths {
            let photo = if let Some(at) = before.iter().position(|photo| photo.path == path) {
                before.remove(at)
            } else if let Some(at) = self.neighbors.iter().position(|photo| photo.path == path) {
                self.neighbors.remove(at)
            } else {
                Photo::new(path)
            };
            // The state learns what was read of a photo before it was shown.
            match photo.dimensions {
                Some((width, height)) => self.state.set_dimensions(&photo.path, width, height),
                None if photo.error.is_some() => self.state.set_unreadable(&photo.path),
                None => {}
            }
            self.shown.push(photo);
        }
    }

    /// Once every photo shown has a picture or says why it can't, the last photos' pictures go,
    /// and so does "Loading…". After a format switched to zoomed in, they wait for a picture as
    /// sharp as the zoom needs.
    fn check_arrived(&mut self) {
        let arrived = self.shown.iter().all(|photo| {
            photo.settled() && (!self.wait_for_sharp || photo.error.is_some() || self.sharp(photo))
        });
        if arrived {
            self.stale = None;
            self.wait_for_sharp = false;
            self.loading_notice = None;
            self.show_loading = false;
        }
    }

    /// Whether a photo shown has the picture its zoom needs: nothing more is wanted of it, or
    /// what's wanted was made and came out no better, as a copy that couldn't be shrunk. Its full
    /// picture alone isn't it while a copy at the zoom is wanted: below 50% `pictures::best`
    /// draws the fitted picture until the copy is made, as the full one would shimmer.
    fn sharp(&self, photo: &Photo) -> bool {
        pictures::wanted(&self.state, &photo.path, photo.have())
            .is_none_or(|wanted| photo.loaded == Some(wanted))
    }

    /// After photos joined those shown: "Loading…" shows in their cells if they take a while.
    fn await_pictures(&mut self, cx: &mut Context<Self>) {
        self.check_arrived();
        let waiting = self.loading_notice.is_some() || self.show_loading;
        if !waiting && !self.shown.iter().all(Photo::settled) {
            self.start_loading_notice(cx);
        }
    }

    /// The photos next to those shown, the ones stepping heads for first, each with how many
    /// photos are shown with it.
    fn neighbor_paths(&self) -> Vec<(PathBuf, usize)> {
        let back = match self.heading {
            Step::Previous => Step::Next,
            _ => Step::Previous,
        };
        let mut paths = Vec::new();
        for (at, step) in [self.heading, back].into_iter().enumerate() {
            let shot = self.state.destination_shot(step);
            let photos = shot.len();
            paths.extend(shot.into_iter().map(|path| (path.to_path_buf(), photos)));
            // Stepping by shot alone, after what's ahead, the shot's other formats, which a
            // switch shows in the photo's place, alone.
            if at == 0 {
                let others = self.state.other_formats().into_iter();
                paths.extend(others.map(|path| (path.to_path_buf(), 1)));
            }
        }
        paths
    }

    /// Lets go of what was made ahead of the photos next to those shown, for a test of what shows
    /// before it's made.
    #[cfg(test)]
    pub fn forget_made_ahead(&mut self) {
        self.neighbors.clear();
    }

    /// The pictures the frames drew since this was last asked, each frame's in turn, for a test.
    #[cfg(test)]
    pub fn take_drawn(&mut self) -> Vec<ImageId> {
        mem::take(&mut self.drawn_log)
    }

    /// Lets go of what was made for photos no longer next to those shown.
    fn keep_neighbors(&mut self) {
        let next_to = self.neighbor_paths();
        self.neighbors
            .retain(|neighbor| next_to.iter().any(|(path, _)| path == &neighbor.path));
    }

    /// Waits for stepping to stop, then makes what's needed.
    fn settle_stepping(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |viewer, cx| {
            cx.background_executor().timer(STEP_SETTLE_DELAY).await;
            let _ = viewer.update(cx, |viewer, cx| {
                viewer.step_settle = None;
                viewer.update_loading(cx);
            });
        })
    }

    /// Steps from a toolbar button, leaving the keyboard with the viewer.
    fn go_from_toolbar(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.go(step, cx);
        window.focus(&self.focus_handle, cx);
    }

    /// Steps as `stepping` says, as the toolbar's control does: photo by photo, by shot with the
    /// photo alone, or side by side. The photo stays open at the same zoom, and photos opened
    /// later step the same way. Editing doesn't step, and shows the photo alone or the whole
    /// shot as the edit is.
    fn set_stepping(&mut self, stepping: Stepping, cx: &mut Context<Self>) {
        if self.editing.is_some() || self.state.stepping() == stepping {
            return;
        }
        self.state.set_stepping(stepping);
        let (side_by_side, by_shot) = (self.state.is_side_by_side(), self.state.is_by_shot());
        AppSettings::update(cx, |settings| {
            settings.side_by_side = side_by_side;
            settings.step_by_shot = by_shot;
        });
        self.shown_changed(cx);
    }

    /// Steps as `stepping` says, from the toolbar, leaving the keyboard with the viewer.
    fn set_stepping_from_toolbar(
        &mut self,
        stepping: Stepping,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_stepping(stepping, cx);
        window.focus(&self.focus_handle, cx);
    }

    /// Formats Side by Side: shows the photo with the others of its name, or alone again,
    /// stepping as it did before, by shot or photo by photo.
    fn toggle_side_by_side(&mut self, cx: &mut Context<Self>) {
        let stepping = match self.state.stepping() {
            Stepping::SideBySide if self.state.is_by_shot() => Stepping::Shot,
            Stepping::SideBySide => Stepping::Photo,
            Stepping::Photo | Stepping::Shot => Stepping::SideBySide,
        };
        self.set_stepping(stepping, cx);
    }

    /// Step by Shot: steps from one name to the next with the photo shown alone, side by side
    /// off, or from stepping so, photo by photo again.
    fn toggle_step_by_shot(&mut self, cx: &mut Context<Self>) {
        let stepping = match self.state.stepping() {
            Stepping::Shot => Stepping::Photo,
            Stepping::Photo | Stepping::SideBySide => Stepping::Shot,
        };
        self.set_stepping(stepping, cx);
    }

    /// Shows the photo with the others of its name, with `on`, or alone, at the same zoom, for
    /// editing the whole shot or the photo alone; the setting stays as it is.
    fn show_side_by_side(&mut self, on: bool, cx: &mut Context<Self>) {
        self.state.set_side_by_side(on);
        self.shown_changed(cx);
    }

    /// After the photos shown changed, side by side turned on or off: each keeps what it has,
    /// the photos next to them are others now, from name to name or from photo to photo, and as
    /// the cells are another size, what they no longer need goes and what they need is made.
    fn shown_changed(&mut self, cx: &mut Context<Self>) {
        self.sync_shown();
        self.keep_neighbors();
        self.prune();
        self.await_pictures(cx);
        self.update_loading(cx);
        cx.notify();
    }

    /// Opens the edit panel on the photo open alone, or closes it as Done Editing does, as the
    /// toolbar's button does.
    fn toggle_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            self.done_editing(Then::StopEditing, window, cx);
        } else {
            self.start_editing(false, None, window, cx);
        }
    }

    /// Edit Photo, or with `shot` Edit Whole Shot, for the photo `target` names, one of those
    /// shown, or else the photo open: opens the edit panel, or switches it between editing the
    /// photo alone and the whole shot, or, when it edits as asked already, closes it as Done
    /// Editing does.
    fn edit_command(
        &mut self,
        shot: bool,
        target: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.editing.as_ref().map(|editing| editing.shot) {
            None => self.start_editing(shot, target, window, cx),
            Some(editing_shot) if editing_shot == shot => {
                self.done_editing(Then::StopEditing, window, cx);
            }
            Some(_) => self.switch_editing(shot, target, window, cx),
        }
    }

    /// Crop, as its key, its menu item or the rail's button asks: opens the crop tool, opening the
    /// edit panel first on the photo `target` names, one of those shown, or else the photo open;
    /// with the tool open, applies the crop.
    fn crop_command(
        &mut self,
        target: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing.is_none() {
            self.start_editing(false, target, window, cx);
        } else if self.is_cropping() {
            self.finish_crop(true, window, cx);
            return;
        }
        let Some(editing) = &mut self.editing else {
            return;
        };
        // A selection not acted on goes with the tool it was made in.
        editing.drop_selection();
        let opened = editing
            .panel
            .update(cx, |panel, cx| panel.start_crop(window, cx));
        if opened {
            self.drag = None;
            // Off a slider, whose keys would move it.
            window.focus(&self.focus_handle, cx);
            self.edited(cx);
        }
    }

    /// A tool's button on the rail: Crop, or a retouch tool.
    fn tool_command(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        match tool {
            Tool::Crop => self.crop_command(None, window, cx),
            _ => self.retouch_command(tool, window, cx),
        }
    }

    /// A retouch tool, the Lasso, the Brush or Heal, as its key, its menu item or the rail's
    /// button asks: opens it, opening the edit panel first, applying a crop being chosen, and
    /// dropping a selection made with another; with it open, closes it.
    fn retouch_command(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_none() {
            self.start_editing(false, None, window, cx);
        }
        let Some(editing) = &mut self.editing else {
            return;
        };
        let open = editing.panel.read(cx).state().retouch_tool() == Some(tool);
        if open {
            self.close_tool(window, cx);
            return;
        }
        editing.crop_drag = None;
        editing.drop_selection();
        let opened = editing
            .panel
            .update(cx, |panel, cx| panel.start_tool(tool, window, cx));
        if opened {
            self.drag = None;
            window.focus(&self.focus_handle, cx);
            self.edited(cx);
        }
    }

    /// Closes the retouch tool open, dropping what's selected.
    fn close_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.drop_selection();
        let closed = editing
            .panel
            .update(cx, |panel, cx| panel.close_tool(window, cx));
        if closed {
            self.edited(cx);
        }
    }

    /// Esc while a retouch tool is open: lets go of the lasso being drawn, or else drops what's
    /// selected, or with nothing selected, closes the tool.
    fn drop_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        if editing.selection.cancel_drawing() {
            editing.lasso_on = None;
            cx.notify();
            return;
        }
        // The wand's clicks waiting go too.
        let waiting = !editing.wand_clicks.is_empty()
            || editing
                .wanding
                .as_ref()
                .is_some_and(|wanding| wanding.picking);
        if editing.drop_selection() || waiting {
            cx.notify();
            return;
        }
        self.close_tool(window, cx);
    }

    /// Retouches what's selected as `kind` says, a Remove, a Blur or a Pixelate, with the
    /// retouch tools' Feather: a step of the edit's own, after which nothing is selected. A
    /// Remove of much of the photo is made, and the user told it fills better in parts.
    fn retouch_selection(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let whole = self.state.whole_dimensions();
        let Some(editing) = &mut self.editing else {
            return;
        };
        if editing.selection.is_drawing() {
            return;
        }
        let feather = editing.panel.read(cx).tool_feather();
        let Some(area) = editing.selection.area(feather) else {
            return;
        };
        let large = matches!(kind, Kind::Remove { .. })
            && whole.is_some_and(|whole| covers_much(&area, whole));
        editing.drop_selection();
        editing
            .panel
            .update(cx, |panel, cx| panel.add_retouch(kind, area, window, cx));
        // Off the action bar's button.
        window.focus(&self.focus_handle, cx);
        if large {
            tell_large_remove(window, cx);
        }
        cx.notify();
    }

    /// Adds what's selected to the area of the layer of the retouch numbered `id`, with
    /// `Op::Add`, or takes it away, as Add to and Take from do: a step of the edit's own, after
    /// which nothing is selected.
    fn reshape_selection(&mut self, id: u64, op: Op, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        if editing.selection.is_drawing() {
            return;
        }
        // The retouch keeps its own feather.
        let Some(area) = editing.selection.area(0.0) else {
            return;
        };
        editing.drop_selection();
        editing.panel.update(cx, |panel, cx| {
            panel.reshape_retouch(id, op, &area, window, cx)
        });
        // Off the action bar's button.
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// Makes the area of `of`, a layer or a retouch, the selection, as its Select Area does, over
    /// the photo open: with no retouch tool open, the Lasso opens for it.
    fn select_area(&mut self, of: AreaOf, window: &mut Window, cx: &mut Context<Self>) {
        if self.retouch_tool().is_none() {
            self.retouch_command(Tool::Lasso, window, cx);
        }
        let path = self.state.path().to_path_buf();
        let Some(editing) = self
            .editing
            .as_mut()
            .filter(|editing| editing.seen.retouching.is_some())
        else {
            return;
        };
        let Some(shapes) = editing
            .panel
            .read(cx)
            .state()
            .area_of(of)
            .map(|area| area.shapes)
        else {
            return;
        };
        editing.drop_selection();
        if editing.selection.set(shapes) {
            editing.selected_on = Some(path);
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// Closes the crop tool, if it's open: keeping the crop, with `apply`, as Done, Enter and
    /// whatever leaves edit mode, saves or copies do first, or taking back what was done in it.
    fn finish_crop(&mut self, apply: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.crop_drag = None;
        let closed = editing.panel.update(cx, |panel, cx| {
            if !panel.state().is_cropping() {
                return false;
            }
            if apply {
                panel.apply_crop(window, cx);
            } else {
                panel.cancel_crop(window, cx);
            }
            true
        });
        if closed {
            self.edited(cx);
        }
    }

    /// Opens the edit panel beside the photo `target` names, one of those shown, or else the
    /// photo open: alone, or with `shot`, side by side with the other formats of its name, all
    /// graded alike. Either way it's in the window, and side by side is as it was once editing
    /// ends.
    fn start_editing(
        &mut self,
        shot: bool,
        target: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = target.filter(|target| target.as_path() != self.state.path());
        if self.editing.is_some()
            || (shot && !self.has_formats())
            || target.as_ref().is_some_and(|target| !self.can_show(target))
        {
            return;
        }
        let side_by_side = self.state.is_side_by_side();
        let opened = target.is_some_and(|target| self.state.open_shown(&target));
        if opened {
            cx.emit(ViewerEvent::Showing(self.state.path().to_path_buf()));
        }
        if !self.can_edit() {
            return;
        }
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        let previous = cx
            .try_global::<PreviousEdit>()
            .and_then(|previous| previous.0.clone())
            .filter(Adjustments::changes_anything);
        let busy = self.job.is_some();
        let edit = previous.as_ref().map(Adjustments::edit);
        let thumbnails = cx.new(|_| LookThumbnails::new(edit));
        let strip = cx.new(|cx| LooksStrip::new(thumbnails.clone(), previous.is_some(), cx));
        let keys = self.focus_handle.clone();
        let panel =
            cx.new(|cx| EditPanel::new(previous, thumbnails.clone(), busy, keys, window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&panel, window, Self::on_panel_event),
            cx.subscribe_in(&strip, window, Self::on_strip_event),
        ];
        let seen = Seen::of(panel.read(cx).state(), 0);
        self.editing = Some(Editing {
            panel,
            strip,
            thumbnails,
            previewing: None,
            shot,
            side_by_side,
            edited: Vec::new(),
            retouched: Vec::new(),
            files: Vec::new(),
            looking: None,
            fills: Vec::new(),
            finished: Vec::new(),
            landed: HashMap::new(),
            shimmering: None,
            shimmer: 0,
            selection: Selection::default(),
            lasso_on: None,
            selected_on: None,
            selection_pictures: Vec::new(),
            veils: Vec::new(),
            wand_clicks: VecDeque::new(),
            wanding: None,
            wand_sources: Vec::new(),
            hovered: None,
            pin_hovered: None,
            bar_hovered: None,
            bar_size: None,
            grading: None,
            worked_out: None,
            crop_drag: None,
            settle: None,
            settled: true,
            seen,
            histogram_of: None,
            counting: None,
            _subscriptions: subscriptions,
        });
        self.hold_edited_photo();
        if side_by_side != shot {
            self.show_side_by_side(shot, cx);
        }
        self.update_grading(cx);
        cx.notify();
    }

    /// Holds the photo open while it's edited alone: should it go, as through another window,
    /// another format of its name doesn't take its place, as the edit is of that photo. Editing
    /// the whole shot, or not editing, one does.
    fn hold_edited_photo(&mut self) {
        let alone = self.editing.as_ref().is_some_and(|editing| !editing.shot);
        self.state.hold(alone);
    }

    /// Goes from editing the photo alone to editing the whole shot, with `shot`, or back to the
    /// photo `target` names alone, one of those shown, or else the photo open. The edit and its
    /// history stay.
    fn switch_editing(
        &mut self,
        shot: bool,
        target: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = target.filter(|target| target.as_path() != self.state.path());
        if self.editing.is_none()
            || (shot && !self.has_formats())
            || target.as_ref().is_some_and(|target| !self.can_show(target))
        {
            return;
        }
        // The crop is chosen for the photos shown: it's applied before others are.
        self.finish_crop(true, window, cx);
        if target.is_some_and(|target| self.state.open_shown(&target)) {
            cx.emit(ViewerEvent::Showing(self.state.path().to_path_buf()));
        }
        if let Some(editing) = &mut self.editing {
            editing.shot = shot;
        }
        self.hold_edited_photo();
        self.show_side_by_side(shot, cx);
        // What was graded of the photos no longer shown goes.
        self.prune_graded();
        self.update_grading(cx);
        cx.notify();
    }

    /// Whether the photo at `path` is shown and can be: it has no reason not to be.
    fn can_show(&self, path: &Path) -> bool {
        self.shown
            .iter()
            .any(|photo| photo.path == path && photo.error.is_none())
    }

    /// Whether the folder has other photos of the open photo's name, its other formats.
    pub fn has_formats(&self) -> bool {
        self.state.formats().len() > 1
    }

    /// What the edit panel edits, for its header: the photo open's file name, or while the whole
    /// shot is edited, its name and the formats shown, as `DSC00001 · ARW, HIF`.
    fn subject(&self) -> Subject {
        let shot = self.editing.as_ref().is_some_and(|editing| editing.shot);
        let open = self.state.path();
        let title = if shot {
            let name = open
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            let formats: Vec<String> = self
                .state
                .shot()
                .into_iter()
                .map(|photo| {
                    photo
                        .extension()
                        .map(|extension| extension.to_string_lossy().to_uppercase())
                        .unwrap_or_default()
                })
                .collect();
            format!("{name} · {}", formats.join(", "))
        } else {
            file_name(open)
        };
        Subject {
            title: title.into(),
            whole_shot: self.has_formats().then_some(shot),
        }
    }

    /// Leaves edit mode, as Done Editing, Edit Photo or Close Photo asks, then does as `then`
    /// says: at once if the edit has nothing unsaved to lose, else once the user has said what to
    /// do with it. Not editing, Close Photo closes the photo.
    fn done_editing(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        // The crop being chosen is kept, and asked about with the rest.
        self.finish_crop(true, window, cx);
        let unsaved = match &self.editing {
            Some(editing) => {
                let photos = self.edited_photos(editing);
                editing.panel.read(cx).state().is_unsaved(&photos)
            }
            None => false,
        };
        if !unsaved {
            self.finish(then, window, cx);
            return;
        }
        let viewer = cx.weak_entity();
        unsaved::ask(
            &file_name(self.state.path()),
            move |answer, window, cx| {
                let _ = viewer.update(cx, |viewer, cx| match answer {
                    Answer::Save => viewer.save_edit(then, window, cx),
                    Answer::Discard => viewer.finish(then, window, cx),
                });
            },
            window,
            cx,
        );
    }

    /// Does as `then` says, once the edit is saved or left.
    fn finish(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        match then {
            Then::KeepEditing => {}
            Then::StopEditing => self.end_editing(window, cx),
            Then::Close => {
                self.end_editing(window, cx);
                cx.emit(ViewerEvent::Close);
            }
        }
    }

    /// Ends edit mode: the photo shows as it is, side by side again if it was, and the edit is
    /// kept for Previous, if it changed anything.
    fn end_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_editing(cx);
        // The panel, which a slider of may have had the keyboard, is gone.
        window.focus(&self.focus_handle, cx);
    }

    /// Ends edit mode, as [`Viewer::end_editing`] does, leaving the keyboard where it is. LaMa's
    /// model is let go of, until a fill asks for it again.
    fn drop_editing(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        engines(cx).release();
        self.hold_edited_photo();
        let images = editing
            .thumbnails
            .update(cx, |thumbnails, _| thumbnails.take_images());
        self.retired.extend(images);
        let selected = editing.selection_pictures.iter();
        self.retired
            .extend(selected.map(|picture| picture.image.clone()));
        self.space = false;
        // Its colors alone: a crop or a turn stays with the photo it was made for.
        let adjustments = editing.panel.read(cx).state().adjustments().colors();
        if adjustments.changes_anything() {
            cx.set_global(PreviousEdit(Some(adjustments)));
        }
        // The photo shows whole again, upright.
        if self.state.set_frame(Geometry::default(), 0.0) {
            self.prune();
            self.update_loading(cx);
        }
        if self.state.is_side_by_side() != editing.side_by_side {
            self.show_side_by_side(editing.side_by_side, cx);
        }
        cx.notify();
    }

    /// Asks the browser to save the edit as a JPEG, which asks where and under which name first,
    /// then to do as `then` says: of the photo open, or while the whole shot is edited, of each
    /// format shown that can be. A crop being chosen is applied first.
    fn save_edit(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        // While a job runs, the browser refuses the save: the crop stays as it is.
        if self.job.is_none() {
            self.finish_crop(true, window, cx);
        }
        let Some(editing) = &self.editing else {
            return;
        };
        let state = editing.panel.read(cx).state();
        if !state.changes_anything() {
            return;
        }
        let photos = self.edited_photos(editing);
        cx.emit(ViewerEvent::SaveEdit(Box::new(SaveEdit {
            photos,
            adjustments: state.adjustments().clone(),
            then,
            panel: editing.panel.entity_id(),
        })));
    }

    /// The browser saved every JPEG of the edit `save` asked to save: if it's of the edit open,
    /// that edit counts as saved as it was then, for the photos `save` offered, those the user
    /// unticked too, and the viewer does as `save` said, asking first if the edit has changed
    /// since, or is of photos it wasn't saved for, as the whole shot after one format. A save
    /// that failed, or was cancelled, comes to nothing here: the edit stays open, still to be
    /// saved.
    pub fn saved(&mut self, save: &SaveEdit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else {
            return;
        };
        if editing.panel.entity_id() != save.panel {
            return;
        }
        editing.panel.update(cx, |panel, cx| {
            panel.mark_saved(&save.adjustments, &save.photos, cx);
        });
        if save.then != Then::KeepEditing {
            self.done_editing(save.then, window, cx);
        }
    }

    /// The photos `editing` is of now, each saved as a JPEG of its own: the photo open, and while
    /// the whole shot is edited, after it the other formats of its name shown that can be.
    fn edited_photos(&self, editing: &Editing) -> Vec<PathBuf> {
        let open = self.state.path().to_path_buf();
        let others = self
            .shown
            .iter()
            .filter(|photo| editing.shot && photo.path != open && photo.error.is_none())
            .map(|photo| photo.path.clone());
        std::iter::once(open.clone()).chain(others).collect()
    }

    /// Asks the browser to put a JPEG of the edit on the clipboard, while editing, if the edit
    /// changes the photo: of the photo `target` names, one of those shown, as a cell's right-click
    /// menu does, or else of the photo open, as the keys do. A crop being chosen is applied first.
    /// Says whether it asked.
    fn copy_edit(
        &mut self,
        target: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // While a job runs, the browser refuses the copy: the crop stays as it is.
        if self.job.is_none() {
            self.finish_crop(true, window, cx);
        }
        let Some(editing) = &self.editing else {
            return false;
        };
        let state = editing.panel.read(cx).state();
        if !state.changes_anything() {
            return false;
        }
        let photo = target
            .filter(|target| self.state.shot().contains(target))
            .unwrap_or_else(|| self.state.path());
        cx.emit(ViewerEvent::CopyEdit {
            photo: photo.to_path_buf(),
            edit: Box::new(state.edit()),
        });
        true
    }

    /// Undo, as its key or menu item asks: the edit's while editing, else the file commands'.
    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.editing {
            Some(editing) => editing.panel.update(cx, |panel, cx| panel.undo(window, cx)),
            None => cx.emit(ViewerEvent::Undo),
        }
    }

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.editing {
            Some(editing) => editing.panel.update(cx, |panel, cx| panel.redo(window, cx)),
            None => cx.emit(ViewerEvent::Redo),
        }
    }

    /// Runs `change` on the edit panel, while it's open.
    fn with_panel(
        &mut self,
        change: impl FnOnce(&mut EditPanel, &mut Window, &mut Context<EditPanel>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editing) = &self.editing {
            editing
                .panel
                .update(cx, |panel, cx| change(panel, window, cx));
        }
    }

    fn on_panel_event(
        &mut self,
        _: &Entity<EditPanel>,
        event: &PanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PanelEvent::Edited => self.edited(cx),
            PanelEvent::Done => self.done_editing(Then::StopEditing, window, cx),
            PanelEvent::Copy => {
                self.copy_edit(None, window, cx);
            }
            PanelEvent::Save => self.save_edit(Then::KeepEditing, window, cx),
            PanelEvent::WholeShot => {
                let shot = self.editing.as_ref().is_some_and(|editing| editing.shot);
                self.switch_editing(!shot, None, window, cx);
            }
            PanelEvent::Browse => self.browse_looks(cx),
            PanelEvent::SelectArea(of) => self.select_area(*of, window, cx),
            PanelEvent::Hover(of) => {
                if let Some(editing) = &mut self.editing
                    && editing.hovered != *of
                {
                    editing.hovered = *of;
                    cx.notify();
                }
            }
            PanelEvent::LookSaved => {
                if let Some(editing) = &self.editing {
                    editing
                        .thumbnails
                        .update(cx, |thumbnails, cx| thumbnails.make_mine(cx));
                    editing.strip.update(cx, |strip, cx| strip.show_mine(cx));
                }
                self.show_looks(true, cx);
            }
        }
    }

    fn on_strip_event(
        &mut self,
        _: &Entity<LooksStrip>,
        event: &StripEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        match event {
            StripEvent::Pick(tile) => {
                editing.previewing = None;
                editing
                    .panel
                    .update(cx, |panel, cx| panel.choose(tile, window, cx));
            }
            StripEvent::Preview(tile) => {
                editing
                    .panel
                    .update(cx, |panel, cx| panel.preview(tile.as_ref(), cx));
                // The look picked already, on its tile, shows nothing new.
                let previewing = editing.panel.read(cx).state().is_previewing();
                editing.previewing = tile.as_ref().filter(|_| previewing).map(|tile| match tile {
                    Tile::NoLook => "no look".into(),
                    Tile::Previous => "the last edit".into(),
                    Tile::Look(look) => looks_strip::look_name(Some(look), cx),
                });
                cx.notify();
            }
            StripEvent::SaveLook => {
                editing
                    .panel
                    .update(cx, |panel, cx| panel.save_as_look(window, cx));
            }
            StripEvent::Fold => self.toggle_looks(cx),
        }
    }

    /// Shows the looks under the photo, or folds them to their bar, as Show Looks does, keeping
    /// it in the settings.
    fn toggle_looks(&mut self, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            self.show_looks(!LooksStrip::is_open(cx), cx);
        }
    }

    /// Shows the looks under the photo, with `open`, or only their bar. Folded, the photo no
    /// longer shows the look the pointer was on.
    fn show_looks(&mut self, open: bool, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        if !open {
            editing.previewing = None;
            editing.strip.update(cx, |strip, _| strip.forget_hover());
            editing
                .panel
                .update(cx, |panel, cx| panel.preview(None, cx));
        }
        AppSettings::update(cx, |settings| settings.looks_strip = open);
        cx.notify();
    }

    /// Opens the looks strip on the look picked, as the panel's Browse asks.
    fn browse_looks(&mut self, cx: &mut Context<Self>) {
        self.show_looks(true, cx);
        if let Some(editing) = &self.editing {
            editing.strip.update(cx, |strip, cx| strip.browse(cx));
        }
    }

    /// The edit, or its history, changed: the photo's fitted picture is graded again at once,
    /// and the one zoomed in past Fit once the edit keeps still. The zoom fits the frame it shows,
    /// as it's turned and cropped, and while the crop is chosen, the whole photo turned inside a
    /// margin. The menus follow.
    fn edited(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let state = editing.panel.read(cx).state();
        let seen = Seen::of(state, editing.seen.patches);
        // Save as Look… keeps the colors alone.
        let (look, colors) = (state.look().cloned(), state.changes_colors());
        if !state.is_previewing() {
            editing.previewing = None;
        }
        // What was selected goes with the retouch tool, and the pins with it, and what the wand
        // does with the wand. The pointer on a row of the panel's list stays there.
        let pin_gone = state.retouch_tool().is_none() && editing.pin_hovered.is_some();
        if state.retouch_tool().is_none() {
            editing.drop_selection();
            editing.pin_hovered = None;
        }
        if state.retouch_tool() != Some(Tool::Wand) {
            editing.wand_clicks.clear();
            editing.wanding = None;
            editing.wand_sources.clear();
        }
        editing
            .strip
            .update(cx, |strip, cx| strip.show_edit(look, colors, cx));
        if !seen.edits() {
            // The edit changes nothing. What was made of it, or is being made, goes, so it never
            // stands in for the next edit. The original shown keeps it.
            editing.edited.clear();
            editing.grading = None;
        }
        if seen.showing.retouches.is_none() {
            editing.retouched.clear();
        }
        if !seen.cropping {
            editing.crop_drag = None;
        }
        if pin_gone {
            editing
                .panel
                .update(cx, |panel, cx| panel.set_pin_hovered(None, cx));
        }
        if seen.version != editing.seen.version {
            editing.settled = false;
            editing.settle = Some(cx.spawn(async move |viewer, cx| {
                cx.background_executor().timer(EDIT_SETTLE_DELAY).await;
                let _ = viewer.update(cx, |viewer, cx| {
                    if let Some(editing) = &mut viewer.editing {
                        editing.settled = true;
                        editing.settle = None;
                    }
                    viewer.update_grading(cx);
                });
            }));
        }
        editing.seen = seen;
        let margin = if seen.cropping { CROP_MARGIN } else { 0.0 };
        if self.state.set_frame(seen.showing.geometry, margin) {
            // Another frame may want pictures of other sizes, and its pictures made anew.
            self.prune();
            self.update_loading(cx);
        } else {
            self.update_grading(cx);
        }
        cx.notify();
    }

    /// Names what the edit panel edits, in its header, as it is now, and tells it the size of the
    /// photo open, which the crop is chosen in pixels of.
    fn update_subject(&self, cx: &mut Context<Self>) {
        if let Some(editing) = &self.editing {
            let subject = self.subject();
            let size = self.state.whole_dimensions();
            editing.panel.update(cx, |panel, cx| {
                panel.set_subject(subject, cx);
                panel.set_photo_size(size, cx);
            });
        }
    }

    /// Makes what the photos shown need next while editing, unless a picture is being made: the
    /// fitted pictures as the edit shows the photos now, retouched, graded, turned and cropped,
    /// the photo open's first, then, once the edit keeps still, the pictures zoomed in past Fit,
    /// where those are others. While the original shows in the edit's frame, its pictures come
    /// first, then the edit's, to show again at once. The looks' thumbnails are made of the photo
    /// open's fitted picture, as the edit turns and crops it, but not while the crop is chosen.
    /// The fills the photos' Removes need start too.
    fn update_grading(&mut self, cx: &mut Context<Self>) {
        if self.editing.is_none() {
            return;
        }
        self.update_files(cx);
        self.update_fills(cx);
        self.update_shimmer(cx);
        self.update_wand(cx);
        let patches = patches(cx);
        let Some(editing) = &self.editing else {
            return;
        };
        self.update_subject(cx);
        let open = self.state.path();
        // The photo open first, then the others, in the order of their cells.
        let mut photos: Vec<&Photo> = self
            .shown
            .iter()
            .filter(|photo| photo.error.is_none())
            .collect();
        photos.sort_by_key(|photo| photo.path != open);
        let full_side = |photo: &Photo| photo.dimensions.map(|(width, height)| width.max(height));
        let lead = photos.first().copied().filter(|photo| photo.path == open);
        let fitted = lead.and_then(|photo| photo.fitted.clone());
        let seen = editing.seen;
        if !seen.cropping
            && let (Some(fitted), Some(full)) = (&fitted, lead.and_then(|photo| photo.dimensions))
        {
            let geometry = editing.panel.read(cx).state().geometry();
            editing.thumbnails.update(cx, |thumbnails, cx| {
                thumbnails.set_source(open, fitted, full, geometry, cx);
            });
        }
        if !seen.edits() {
            // Curves draw the histogram of the photo as it is.
            self.count_histogram(fitted, cx);
            return;
        }
        if editing.grading.is_some() {
            return;
        }
        // What the photo shows first; while the original shows, the edit's after it.
        let edit_key = seen.edit_key();
        let mut keys = vec![seen.key()];
        if seen.original {
            keys.push(edit_key);
        }
        let next = keys.into_iter().filter(EditKey::changes).find_map(|key| {
            let made = |picture: &Picture| {
                editing
                    .edited
                    .iter()
                    .any(|edited| edited.source == picture.image.id && edited.key == key)
            };
            // Retouched, a photo's size and file have to be known, its file for its patches.
            let ready = |photo: &Photo| {
                key.retouches.is_none()
                    || (photo.dimensions.is_some() && editing.file_of(&photo.path).is_some())
            };
            let fitted = photos
                .iter()
                .filter(|photo| ready(photo))
                .filter_map(|&photo| photo.fitted.as_ref().map(|picture| (photo, picture)));
            let drawn = photos
                .iter()
                .filter(|photo| editing.settled && ready(photo))
                .filter_map(|&photo| self.current(photo).map(|(picture, _)| (photo, picture)));
            fitted
                .chain(drawn)
                .find(|(_, picture)| !made(picture))
                .map(|(photo, picture)| (photo, picture.clone(), key))
        });
        let Some((photo, source, key)) = next else {
            return;
        };
        let path = photo.path.clone();
        let scale =
            full_side(photo).map_or(1.0, |full| f64::from(source.side) / f64::from(full.max(1)));
        // A look tried in the edit's place is what the photo shows meanwhile.
        let edit = editing.panel.read(cx).state().shown_edit();
        let worked_out = editing
            .worked_out
            .clone()
            .filter(|(colors, retouches, _)| *colors == key.colors && *retouches == key.retouches);
        let id = source.image.id;
        let source_side = source.side;
        let version = seen.version;
        // Local adjustments are graded in, as the colors are; the other retouches make a picture
        // of their own first.
        let adjusted = key.retouches.is_some()
            && edit
                .retouches
                .iter()
                .any(|retouch| !retouch.changes_pixels());
        let pixels: Vec<Retouch> = edit
            .retouches
            .iter()
            .filter(|retouch| key.retouches.is_some() && retouch.changes_pixels())
            .cloned()
            .collect();
        let retouching = if pixels.is_empty() {
            None
        } else {
            let (Some(full), Some(file)) = (photo.dimensions, editing.file_of(&path)) else {
                return;
            };
            // Made of this picture before, by the same retouches and patches, they're kept.
            let made_by = retouch::made_by(&pixels);
            let made = editing
                .retouched
                .iter()
                .find(|made| {
                    made.photo == path
                        && made.source == id
                        && made.retouches == made_by
                        && made.patches == key.patches
                })
                .map(|made| made.picture.clone());
            // A Remove whose fill hasn't landed shows the one it had last.
            let landed = if made.is_some() {
                HashMap::new()
            } else {
                editing.last_landed(&path, &pixels, &retouch::chain(&pixels, full))
            };
            Some(Retouching {
                retouches: pixels,
                made_by,
                full,
                photo: file,
                patches,
                landed,
                made,
            })
        };
        let make = cx.background_spawn(async move {
            // The colors are worked out once a version, if they change anything, or the photo
            // has local adjustments.
            let grading = (key.colors.is_some() || adjusted).then(|| match worked_out {
                Some((_, _, grading)) => grading,
                None => Arc::new(Grading::of(&edit)),
            });
            let colors = grading.as_deref().map(|grading| {
                let Grading {
                    pipeline,
                    table,
                    locals,
                } = grading;
                (pipeline, table, locals.as_slice())
            });
            // The retouches are made of the whole picture first, unless they're kept.
            let retouched = retouching.as_ref().and_then(|retouching| {
                if retouching.made.is_some() {
                    return None;
                }
                let Retouching {
                    retouches,
                    full,
                    photo,
                    patches,
                    landed,
                    ..
                } = retouching;
                let made = pictures::retouched(&source, *full, retouches, patches, photo, landed)?;
                Some((made, retouching.made_by))
            });
            let kept = retouching
                .as_ref()
                .and_then(|retouching| retouching.made.as_ref());
            let from = retouched
                .as_ref()
                .map(|(made, _)| made)
                .or(kept)
                .unwrap_or(&source);
            let picture = pictures::edited(from, &key.geometry, colors, key.vignette, scale);
            (grading, retouched, picture)
        });
        let task = cx.spawn(async move |viewer, cx| {
            let (grading, retouched, picture) = make.await;
            let _ = viewer.update(cx, |viewer, cx| {
                let made = EditOf {
                    photo: path,
                    source: id,
                    source_side,
                    key,
                    version,
                    of_edit: key == edit_key,
                };
                viewer.made_edited(made, grading, retouched, picture, cx);
            });
        });
        if let Some(editing) = &mut self.editing {
            editing.grading = Some((id, version, task));
        }
    }

    /// Looks at the file of each photo shown whose file isn't known yet, in the background: its
    /// fills' patches are kept by it.
    fn update_files(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        if editing.looking.is_some() {
            return;
        }
        let paths: Vec<PathBuf> = self
            .shown
            .iter()
            .filter(|photo| photo.error.is_none())
            .filter(|photo| !editing.files.iter().any(|(path, _)| *path == photo.path))
            .map(|photo| photo.path.clone())
            .collect();
        if paths.is_empty() {
            return;
        }
        let look = cx.background_spawn(async move {
            paths
                .into_iter()
                .map(|path| {
                    let file = PhotoKey::of(&path).ok();
                    (path, file)
                })
                .collect::<Vec<_>>()
        });
        editing.looking = Some(cx.spawn(async move |viewer, cx| {
            let files = look.await;
            let _ = viewer.update(cx, |viewer, cx| {
                if let Some(editing) = &mut viewer.editing {
                    editing.looking = None;
                    editing.files.extend(files);
                }
                viewer.update_grading(cx);
                cx.notify();
            });
        }));
    }

    /// Starts the fills the Removes need for the photos shown, the newest Remove first, one at a
    /// time for each photo, and stops those no longer needed: their Removes gone, or making
    /// something else of the photo, as when a retouch before them changed, or their photos no
    /// longer shown. None starts while a retouch's slider is dragged, which would change what's
    /// filled at every move.
    fn update_fills(&mut self, cx: &mut Context<Self>) {
        let patches = patches(cx);
        let engines = engines(cx);
        let Some(editing) = &mut self.editing else {
            return;
        };
        let state = editing.panel.read(cx).state();
        // A hidden layer has no fill, and those above it are filled without it.
        let retouches = state.retouches();
        let start = state.retouches_committed();
        // What the retouches make of each photo shown, which goes by its size, once it's known.
        let shown: Vec<(&Photo, (u32, u32), Vec<u64>)> = self
            .shown
            .iter()
            .filter(|photo| photo.error.is_none())
            .filter_map(|photo| {
                let full = photo.dimensions?;
                Some((photo, full, retouch::chain(&retouches, full)))
            })
            .collect();
        editing.fills.retain(|fill| {
            shown.iter().any(|(photo, _, made)| {
                photo.path == fill.photo
                    && retouches
                        .iter()
                        .zip(made)
                        .any(|(retouch, &made)| fill.fills(&fill.photo, retouch.id, made))
            })
        });
        // The patch each Remove has whole now is the one it shows until its next is whole.
        for (photo, full, made) in &shown {
            let Some(file) = editing.file_of(&photo.path) else {
                continue;
            };
            for (retouch, &made) in retouches.iter().zip(made) {
                let key = PatchKey {
                    photo: file.clone(),
                    made,
                };
                if matches!(retouch.kind, Kind::Remove { .. })
                    && patches.full(&key).is_some_and(|patch| patch.photo == *full)
                {
                    let landed = editing.landed.entry(photo.path.clone()).or_default();
                    landed.insert(retouch.id, made);
                }
            }
        }
        if !start {
            return;
        }
        for (photo, full, made) in shown {
            if editing.fills.iter().any(|fill| fill.photo == photo.path) {
                continue;
            }
            let Some(file) = editing.file_of(&photo.path) else {
                continue;
            };
            let finished = &editing.finished;
            let next = fills::next_to_fill(&retouches, &made, |made| {
                let ended = finished
                    .iter()
                    .any(|(path, filled)| *path == photo.path && *filled == made);
                let key = PatchKey {
                    photo: file.clone(),
                    made,
                };
                !ended && patches.full(&key).is_none()
            });
            let Some(at) = next else {
                continue;
            };
            // What the screen shows first: as sharp as the picture Fit draws.
            let shown = match (photo.dimensions, &photo.fitted) {
                (Some((width, height)), Some(fitted)) => {
                    fills::shown_halvings(width.max(height), fitted.side)
                }
                _ => 0,
            };
            let request = fills::Request {
                path: photo.path.clone(),
                photo: file,
                full,
                retouches: retouches.clone(),
                at,
                shown,
            };
            let (retouch, made) = (retouches[at].id, made[at]);
            let fill = start_fill(request, retouch, made, patches.clone(), engines.clone(), cx);
            editing.fills.push(fill);
        }
    }

    /// A patch of the fill of the Remove numbered `retouch` of the photo at `photo`, as `made`
    /// says it makes the photo, landed in the shared patches, every part of its hole in it if
    /// `whole`: the pictures with retouches are made again, and with every part, its area waits no
    /// longer.
    fn fill_landed(
        &mut self,
        photo: &Path,
        retouch: u64,
        made: u64,
        whole: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(editing) = &mut self.editing {
            editing.seen.patches += 1;
            for fill in &mut editing.fills {
                if fill.fills(photo, retouch, made) {
                    fill.shown |= whole;
                }
            }
        }
        self.update_grading(cx);
        cx.notify();
    }

    /// Steps the shimmer over the areas waiting for their fills while any is, and stops once
    /// none is.
    fn update_shimmer(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        if !editing.fills.iter().any(|fill| !fill.shown) {
            editing.shimmering = None;
            return;
        }
        if editing.shimmering.is_some() {
            return;
        }
        editing.shimmering = Some(cx.spawn(async move |viewer, cx| {
            loop {
                cx.background_executor().timer(SHIMMER_STEP).await;
                let going = viewer.update(cx, |viewer, cx| {
                    let Some(editing) = &mut viewer.editing else {
                        return false;
                    };
                    editing.shimmer = editing.shimmer.wrapping_add(1);
                    cx.notify();
                    editing.fills.iter().any(|fill| !fill.shown)
                });
                if !matches!(going, Ok(true)) {
                    break;
                }
            }
            let _ = viewer.update(cx, |viewer, _| {
                if let Some(editing) = &mut viewer.editing {
                    editing.shimmering = None;
                }
            });
        }));
    }

    /// The fill of the Remove numbered `retouch` of the photo at `path`, as `made` says it makes
    /// the photo, ended as `outcome` says: the next starts, and one that ran to its end isn't
    /// asked for again. One that ended with no patch no longer shows the one its Remove had
    /// last.
    fn fill_ended(
        &mut self,
        path: &Path,
        retouch: u64,
        made: u64,
        outcome: fills::Outcome,
        cx: &mut Context<Self>,
    ) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing
            .fills
            .retain(|fill| !fill.fills(path, retouch, made));
        if outcome != fills::Outcome::Cancelled {
            editing.finished.push((path.to_path_buf(), made));
        }
        if matches!(outcome, fills::Outcome::Nothing | fills::Outcome::Failed(_)) {
            editing.seen.patches += 1;
            cx.notify();
        }
        // A Remove that asked for LaMa, filled with the fill built in: said once.
        if let Some(why) = engines(cx).trouble()
            && !cx.default_global::<ToldFilledWithBuiltIn>().0
        {
            cx.set_global(ToldFilledWithBuiltIn(true));
            cx.emit(ViewerEvent::FilledWithBuiltIn(why));
        }
        self.update_grading(cx);
    }

    /// Counts the histogram of `fitted`, the photo open's fitted picture as it is, for Curves,
    /// unless the panel has it or it's being counted.
    fn count_histogram(&mut self, fitted: Option<Picture>, cx: &mut Context<Self>) {
        let (Some(editing), Some(fitted)) = (&mut self.editing, fitted) else {
            return;
        };
        let id = fitted.image.id;
        if editing.histogram_of == Some((id, None)) || editing.counting.is_some() {
            return;
        }
        let count = cx.background_spawn(async move { pictures::histogram(&fitted) });
        editing.counting = Some(cx.spawn(async move |viewer, cx| {
            let histogram = count.await;
            let _ = viewer.update(cx, |viewer, cx| {
                let Some(editing) = &mut viewer.editing else {
                    return;
                };
                editing.counting = None;
                // An edit begun meanwhile has a histogram of its own.
                if let Some(histogram) = histogram.filter(|_| !editing.seen.edits()) {
                    editing.histogram_of = Some((id, None));
                    editing
                        .panel
                        .update(cx, |panel, cx| panel.set_histogram(histogram, cx));
                }
            });
        }));
    }

    /// Takes the picture made of a photo's picture as the edit shows it, with its histogram,
    /// `made` says which and for what, its colors worked out as `grading`, if it's graded, and its
    /// retouches made of the whole picture as `retouched`, with what they make of the photo, if
    /// they were made for it. The histogram of the photo open's fitted picture is for Curves: of
    /// the part a crop keeps.
    fn made_edited(
        &mut self,
        made: EditOf,
        grading: Option<Arc<Grading>>,
        retouched: Option<(Picture, u64)>,
        picture: Option<(Picture, Histogram)>,
        cx: &mut Context<Self>,
    ) {
        let open_fitted = self
            .shown
            .iter()
            .find(|photo| photo.path == self.state.path())
            .and_then(|photo| photo.fitted.as_ref())
            .map(|picture| picture.image.id);
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.grading = None;
        let EditOf {
            photo,
            source,
            source_side,
            key,
            version,
            of_edit,
        } = made;
        // The colors last worked out are kept for the next picture.
        if let Some(grading) = grading {
            editing.worked_out = Some((key.colors, key.retouches, grading));
        }
        // The newest retouched of each picture is kept.
        if let Some((retouched, made_by)) = retouched {
            editing
                .retouched
                .retain(|kept| kept.photo != photo || kept.source != source);
            editing.retouched.push(Retouched {
                photo: photo.clone(),
                source,
                retouches: made_by,
                patches: key.patches,
                picture: retouched,
            });
        }
        if let Some((picture, histogram)) = picture {
            let newer = editing
                .histogram_of
                .is_none_or(|(_, of)| of.is_none_or(|of| of <= version));
            // Curves draw the edit's, not the original's shown in its place.
            if Some(source) == open_fitted && newer && of_edit {
                editing.histogram_of = Some((source, Some(version)));
                editing
                    .panel
                    .update(cx, |panel, cx| panel.set_histogram(histogram, cx));
            }
            // Only the newest made of each picture is kept, as the edit shows it, and in the edit's
            // frame as the photo is, for the original.
            let kind = key.shows_edit();
            let alike =
                |edited: &Edited| edited.source == source && edited.key.shows_edit() == kind;
            if !editing
                .edited
                .iter()
                .any(|edited| alike(edited) && edited.version > version)
            {
                editing.edited.retain(|edited| !alike(edited));
                editing.edited.push(Edited {
                    photo,
                    source,
                    source_side,
                    key,
                    version,
                    picture,
                });
            }
        }
        self.prune_graded();
        self.update_grading(cx);
        cx.notify();
    }

    /// Lets go of what was made of the photos no longer shown, and of the pictures a photo no
    /// longer has, as its full picture back at Fit, once one of a picture it has is made to stand
    /// in.
    fn prune_graded(&mut self) {
        let pictures: Vec<(PathBuf, Vec<ImageId>)> = self
            .shown
            .iter()
            .map(|photo| {
                let ids = [&photo.fitted, &photo.full, &photo.scaled]
                    .into_iter()
                    .flatten()
                    .map(|picture| picture.image.id)
                    .collect();
                (photo.path.clone(), ids)
            })
            .collect();
        let Some(editing) = &mut self.editing else {
            return;
        };
        // Whether it was made of a picture its photo has now.
        let current = |edited: &Edited| {
            pictures
                .iter()
                .any(|(path, ids)| *path == edited.photo && ids.contains(&edited.source))
        };
        let stood_in_for: Vec<PathBuf> = editing
            .edited
            .iter()
            .filter(|edited| current(edited))
            .map(|edited| edited.photo.clone())
            .collect();
        editing.edited.retain(|edited| {
            let shown = pictures.iter().any(|(path, _)| *path == edited.photo);
            shown && (current(edited) || !stood_in_for.contains(&edited.photo))
        });
        // What was retouched of a picture its photo no longer has goes with it.
        editing.retouched.retain(|retouched| {
            pictures
                .iter()
                .any(|(path, ids)| *path == retouched.photo && ids.contains(&retouched.source))
        });
    }

    /// The picture to draw of `photo` in place of its own, as the edit shows it, or while the
    /// original shows, with the photo's own colors in the edit's frame: the sharpest of those
    /// made for what the photo shows now, or else the newest made of the photo in the same frame,
    /// graded or not as now, which has its shape. `None` when the photo shows as it is, or
    /// before one is made.
    fn edited_picture(&self, photo: &Photo) -> Option<&Picture> {
        let editing = self.editing.as_ref()?;
        let seen = editing.seen;
        if !seen.changes() {
            return None;
        }
        let key = seen.key();
        let drawn = self.state.drawn_side_of(&photo.path)?;
        let has: Vec<ImageId> = [&photo.scaled, &photo.full, &photo.fitted]
            .into_iter()
            .flatten()
            .map(|picture| picture.image.id)
            .collect();
        /// The sharpest of `edited` for the whole photo drawn `drawn` pixels long, by the
        /// pictures they were made of.
        fn sharpest(edited: Vec<&Edited>, drawn: u32) -> Option<&Picture> {
            let sides: Vec<Option<u32>> = edited
                .iter()
                .map(|edited| Some(edited.source_side))
                .collect();
            let at = pictures::best(drawn, &sides)?;
            edited.get(at).copied().map(|edited| &edited.picture)
        }
        let of_photo = || {
            editing
                .edited
                .iter()
                .filter(|edited| edited.photo == photo.path)
        };
        let now: Vec<&Edited> = of_photo()
            .filter(|edited| edited.key == key && has.contains(&edited.source))
            .collect();
        if !now.is_empty() {
            return sharpest(now, drawn);
        }
        // As the edit shows it, or as the photo is for the original, as now, in the same frame.
        let framed = || {
            of_photo().filter(|edited| {
                edited.key.geometry == key.geometry && edited.key.shows_edit() == key.shows_edit()
            })
        };
        let newest = framed().map(|edited| edited.version).max()?;
        let newest = framed().filter(|edited| edited.version == newest).collect();
        sharpest(newest, drawn)
    }

    fn has_picture(&self) -> bool {
        self.shown.iter().any(Photo::has_picture)
    }

    /// Changes the zoom, as a command does; not while the crop is chosen, which shows the photo
    /// fitted.
    fn zoom(&mut self, change: impl FnOnce(&mut ViewerState), cx: &mut Context<Self>) {
        if self.is_cropping() {
            return;
        }
        change(&mut self.state);
        self.zoomed(cx);
    }

    /// Changes the zoom from a toolbar button, leaving the keyboard with the viewer.
    fn zoom_from_toolbar(
        &mut self,
        change: impl FnOnce(&mut ViewerState),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.zoom(change, cx);
        window.focus(&self.focus_handle, cx);
    }

    /// After the zoom has changed: the pictures it no longer needs go, the full pictures are made
    /// if they're needed now, and once the zoom keeps still, copies at its level if those are.
    fn zoomed(&mut self, cx: &mut Context<Self>) {
        self.prune();
        self.zoom_settled = false;
        self.zoom_settle = Some(cx.spawn(async move |viewer, cx| {
            cx.background_executor().timer(ZOOM_SETTLE_DELAY).await;
            let _ = viewer.update(cx, |viewer, cx| {
                viewer.zoom_settled = true;
                viewer.update_loading(cx);
            });
        }));
        self.update_loading(cx);
        cx.notify();
    }

    /// Where a point in the window is in the cell under it, or the nearest one: the photos zoom
    /// around the same point of each cell.
    fn local(&self, position: Point<Pixels>) -> Option<(f32, f32)> {
        let (pane, _) = self.pane?;
        let at = position - pane.origin;
        Some(self.state.in_cell(at.x.as_f32(), at.y.as_f32()))
    }

    /// A press starts a drag, if the photo is larger than its cell; a double-click switches
    /// between Fit and 100% at its point. While the crop is chosen, it takes the crop; while a
    /// retouch tool is open, it draws a lasso, unless Space is held, which drags.
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_cropping() {
            self.crop_pressed(event, window, cx);
        } else if let Some(tool) = self.retouch_tool().filter(|_| !self.space) {
            if tool.brushes() {
                self.stroke_pressed(tool, event, cx);
            } else if tool == Tool::Wand {
                self.wand_pressed(event, cx);
            } else {
                self.lasso_pressed(event, cx);
            }
        } else if event.click_count == 2 {
            self.drag = None;
            let anchor = self.local(event.position);
            self.zoom(|state| state.toggle_actual_size(anchor), cx);
        } else {
            self.pan_pressed(event, cx);
        }
    }

    /// A press that drags the picture, if it's larger than its cell: with the left button, or
    /// with the middle one while a retouch tool is open.
    fn pan_pressed(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.state.can_pan() {
            self.drag = Some(event.position);
            self.drag_button = event.button;
            cx.notify();
        }
    }

    /// The retouch tool open, if one is.
    fn retouch_tool(&self) -> Option<Tool> {
        let editing = self.editing.as_ref()?;
        editing.seen.retouching
    }

    /// A press while the Lasso is open begins a lasso over the photo under it, which does to the
    /// selection what the Lasso's mode says, or with Shift adds to it, with Alt takes away from it
    /// and with both is a new one. A double-click with nothing selected switches between Fit and
    /// 100%, as without the tool.
    fn lasso_pressed(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else {
            return;
        };
        if event.click_count >= 2 {
            if editing.selection.is_empty() {
                self.drag = None;
                let anchor = self.local(event.position);
                self.zoom(|state| state.toggle_actual_size(anchor), cx);
            }
            return;
        }
        let Some(path) = self.photo_at(event.position) else {
            return;
        };
        let Some(drawn) = self.drawn_of(&path) else {
            return;
        };
        let at = (
            f64::from(event.position.x.as_f32()),
            f64::from(event.position.y.as_f32()),
        );
        let Some(editing) = &mut self.editing else {
            return;
        };
        let point = selection::upright_at(drawn, &editing.seen.showing.geometry, at);
        let mode = AppSettings::get(cx).selecting.of(Tool::Lasso);
        let making = Making::of(event.modifiers.shift, event.modifiers.alt, mode);
        editing.selection.begin(point, at, making);
        editing.lasso_on = Some(path);
        cx.notify();
    }

    /// A press while the Brush or Heal is open, `tool`, begins a stroke over the photo under it,
    /// of the brush's size: with the Brush, painting on the selection, or with Alt taking away
    /// from it; with Heal, to take out what it goes over once it's let go. Every click paints:
    /// a click alone, a dot.
    fn stroke_pressed(&mut self, tool: Tool, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(path) = self.photo_at(event.position) else {
            return;
        };
        let (Some(drawn), Some(whole)) = (self.drawn_of(&path), self.state.size_of(&path)) else {
            return;
        };
        let at = (
            f64::from(event.position.x.as_f32()),
            f64::from(event.position.y.as_f32()),
        );
        let Some(editing) = &mut self.editing else {
            return;
        };
        let geometry = editing.seen.showing.geometry;
        let radius = editing.panel.read(cx).brush_radius();
        let point = selection::upright_at(drawn, &geometry, at);
        let making = if tool == Tool::Heal {
            Making::Add
        } else {
            Making::painting(event.modifiers.alt)
        };
        // A point every quarter of the brush, as drawn: closer adds nothing to see.
        let step = brush_on_screen(radius, whole, drawn, &geometry) / 4.0;
        editing
            .selection
            .begin_stroke(radius, point, at, making, step);
        editing.lasso_on = Some(path);
        cx.notify();
    }

    /// A press while the Wand is open, on the photo drawn under it, picks the part of it like the
    /// pixel pressed, in the background, which does to the selection what the Wand's mode says, or
    /// with Shift is added to it, with Alt is taken away from it and with both is a new one. The
    /// second press of a double-click picks nothing more.
    fn wand_pressed(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.click_count >= 2 {
            return;
        }
        let Some(path) = self.photo_at(event.position) else {
            return;
        };
        let Some(frame) = self
            .frame_bounds(&path)
            .filter(|frame| frame.contains(&event.position))
        else {
            return;
        };
        let at = (
            f64::from(event.position.x.as_f32()),
            f64::from(event.position.y.as_f32()),
        );
        let Some(editing) = &mut self.editing else {
            return;
        };
        let point = selection::upright_at(drawn(frame), &editing.seen.showing.geometry, at);
        let (tolerance, contiguous) = editing.panel.read(cx).wand();
        let mode = AppSettings::get(cx).selecting.of(Tool::Wand);
        editing.wand_clicks.push_back(WandClick {
            photo: path,
            at: point,
            making: Making::of(event.modifiers.shift, event.modifiers.alt, mode),
            tolerance,
            contiguous,
        });
        self.update_wand(cx);
    }

    /// Picks what the wand's first click waiting picks, in the background, making the picture it
    /// picks from first, unless it's kept for the photo with the retouches it has now; or with
    /// none waiting, while the Wand is open, makes that picture ahead for the photo open, so a
    /// click picks at once. One thing at a time; a click waits for its photo's file to be known
    /// if the photo has retouches.
    fn update_wand(&mut self, cx: &mut Context<Self>) {
        let patches = patches(cx);
        let open = self.state.path().to_path_buf();
        let Some(editing) = &mut self.editing else {
            return;
        };
        if editing.wanding.is_some() {
            return;
        }
        let state = editing.panel.read(cx).state();
        if state.retouch_tool() != Some(Tool::Wand) {
            editing.wand_clicks.clear();
            return;
        }
        // A click on a photo no longer shown, as after a step, picks nothing.
        let shown = &self.shown;
        editing.wand_clicks.retain(|click| {
            shown
                .iter()
                .any(|photo| photo.path == click.photo && photo.error.is_none())
        });
        // Made ahead for the photo open, once it's shown and the retouches are let go of, as a
        // slider dragged changes them at every move.
        let ahead = state.retouches_committed() && shown.iter().any(|photo| photo.path == open);
        let path = match editing.wand_clicks.front() {
            Some(click) => click.photo.clone(),
            None if ahead => open,
            None => return,
        };
        let retouches: Vec<Retouch> = state
            .retouches()
            .into_iter()
            .filter(|retouch| retouch.changes_pixels())
            .collect();
        let made_by = retouch::made_by(&retouches);
        let landed = editing.seen.patches;
        // Those of photos no longer shown go.
        editing
            .wand_sources
            .retain(|source| shown.iter().any(|photo| photo.path == source.photo));
        let kept = editing
            .wand_sources
            .iter()
            .find(|source| {
                source.photo == path && source.retouches == made_by && source.patches == landed
            })
            .map(|source| source.picture.clone());
        let picking = !editing.wand_clicks.is_empty();
        if !picking && kept.is_some() {
            return;
        }
        let file = editing.file_of(&path);
        if !retouches.is_empty() && file.is_none() {
            return;
        }
        // A Remove whose fill hasn't landed shows the one it had last, as on the screen.
        let last = match shown.iter().find(|photo| photo.path == path) {
            Some(Photo {
                dimensions: Some(full),
                ..
            }) if kept.is_none() => {
                editing.last_landed(&path, &retouches, &retouch::chain(&retouches, *full))
            }
            _ => HashMap::new(),
        };
        let click = editing.wand_clicks.pop_front();
        let work = cx.background_spawn(async move {
            let (picture, made) = match kept.flatten() {
                Some(picture) => (Some(picture), None),
                None => {
                    let picture = wand_picture(&path, &retouches, &patches, file.as_ref(), &last)
                        .ok()
                        .map(Arc::new);
                    let source = WandSource {
                        photo: path,
                        retouches: made_by,
                        patches: landed,
                        picture: picture.clone(),
                    };
                    (picture, Some(source))
                }
            };
            let picked = click.as_ref().zip(picture).and_then(|(click, picture)| {
                retouch::wand(&picture, click.at, click.tolerance, click.contiguous)
            });
            (made, click, picked)
        });
        let task = cx.spawn(async move |viewer, cx| {
            let (made, click, picked) = work.await;
            let _ = viewer.update(cx, |viewer, cx| viewer.wand_done(made, click, picked, cx));
        });
        editing.wanding = Some(Wanding {
            picking,
            _task: task,
        });
    }

    /// The wand's work in the background ended: the picture it made to pick from is kept, and
    /// what its click picked goes into the selection, as the click says, while the Wand is open.
    /// The next click is picked then.
    fn wand_done(
        &mut self,
        made: Option<WandSource>,
        click: Option<WandClick>,
        picked: Option<Shape>,
        cx: &mut Context<Self>,
    ) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.wanding = None;
        if let Some(made) = made {
            editing
                .wand_sources
                .retain(|source| source.photo != made.photo);
            editing.wand_sources.push(made);
        }
        let open = editing.panel.read(cx).state().retouch_tool() == Some(Tool::Wand);
        if let (true, Some(click), Some(shape)) = (open, click, picked)
            && editing.selection.put(shape, click.making)
        {
            editing.selected_on = Some(click.photo);
            cx.notify();
        }
        self.update_wand(cx);
    }

    /// The pointer moved while a lasso is drawn: it goes on to where the pointer is, a point a
    /// screen pixel or more from the last.
    fn lasso_dragged(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Let go of outside the window, the button can come up without an event to say so.
        if event.pressed_button != Some(MouseButton::Left) {
            self.end_drag(window, cx);
            return;
        }
        let Some(path) = self
            .editing
            .as_ref()
            .and_then(|editing| editing.lasso_on.clone())
        else {
            return;
        };
        let Some(drawn) = self.drawn_of(&path) else {
            return;
        };
        let Some(editing) = &mut self.editing else {
            return;
        };
        let at = (
            f64::from(event.position.x.as_f32()),
            f64::from(event.position.y.as_f32()),
        );
        let point = selection::upright_at(drawn, &editing.seen.showing.geometry, at);
        if editing.selection.extend(point, at) {
            cx.notify();
        }
    }

    /// Moves the picture with the pointer while it's dragged, or the crop, or draws the lasso.
    fn drag_to(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer_moved(event.position, cx);
        let Some(editing) = &self.editing else {
            self.pan_to(event, window, cx);
            return;
        };
        if editing.crop_drag.is_some() {
            self.crop_dragged(event, window, cx);
        } else if editing.selection.is_drawing() {
            self.lasso_dragged(event, window, cx);
        } else {
            self.pan_to(event, window, cx);
        }
    }

    /// Moves the picture with the pointer while it's dragged.
    fn pan_to(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.drag else {
            return;
        };
        // Let go of outside the window, the button can come up without an event to say so.
        if event.pressed_button != Some(self.drag_button) {
            self.end_drag(window, cx);
            return;
        }
        self.drag = Some(event.position);
        let moved = event.position - from;
        self.state.pan_by(moved.x.as_f32(), moved.y.as_f32());
        cx.notify();
    }

    /// The button was let go: a drag ends, of the picture or the crop, and a lasso or stroke
    /// being drawn closes, or with Heal, is taken out of the photo at once.
    fn end_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut changed = self.drag.take().is_some();
        let healing = self.retouch_tool() == Some(Tool::Heal);
        let mut healed = None;
        if let Some(editing) = &mut self.editing {
            changed |= editing.crop_drag.take().is_some();
            if editing.selection.is_drawing() {
                if healing {
                    healed = editing.selection.take();
                } else if editing.selection.close() {
                    editing.selected_on = editing.lasso_on.clone();
                }
                editing.lasso_on = None;
                changed = true;
            }
        }
        if let (Some(shape), Some(editing)) = (healed, &self.editing) {
            let feather = editing.panel.read(cx).tool_feather();
            let area = Area {
                shapes: vec![(Op::Add, shape)],
                feather,
            };
            let heal = new_remove(Some(Tool::Heal), cx);
            editing
                .panel
                .update(cx, |panel, cx| panel.add_retouch(heal, area, window, cx));
        }
        if changed {
            cx.notify();
        }
    }

    /// The pointer went to `position` in the window: a brush follows it, while one is open.
    fn pointer_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let brushing = self.retouch_tool().is_some_and(Tool::brushes);
        let at = brushing.then_some(position);
        if self.pointer != at {
            self.pointer = at;
            cx.notify();
        }
    }

    /// Where the frame of the photo at `path`, one of those shown, is drawn in the window, as the
    /// edit shows it: whole and turned while the crop is chosen.
    fn frame_bounds(&self, path: &Path) -> Option<Bounds<Pixels>> {
        let (pane, scale) = self.pane?;
        let cell = self
            .state
            .shot()
            .into_iter()
            .zip(self.state.cells())
            .find(|(shown, _)| *shown == path)
            .map(|(_, cell)| cell)?;
        let at = self.state.bounds_of(path)?;
        Some(placed(
            pane,
            ImageBounds {
                left: cell.left + at.left,
                top: cell.top + at.top,
                ..at
            },
            scale,
        ))
    }

    /// Where the frame of the photo at `path` is drawn, for the selection's points.
    fn drawn_of(&self, path: &Path) -> Option<Drawn> {
        Some(drawn(self.frame_bounds(path)?))
    }

    /// Where the photo at `path`, one of those shown, is drawn while the crop is chosen, whole
    /// and turned, in the window, with that frame's size and the photo's.
    fn crop_frame(&self, path: &Path, cx: &App) -> Option<CropFrame> {
        let editing = self.editing.as_ref()?;
        let bounds = self.frame_bounds(path)?;
        let whole = self.state.size_of(path)?;
        let turn = editing.panel.read(cx).state().geometry().turn;
        Some(CropFrame {
            photo: bounds,
            frame: turn.size(whole),
            whole,
        })
    }

    /// A press while the crop is chosen: on a handle, inside the crop or outside it, a drag
    /// begins, which moves the handle's sides, moves the crop, or draws a new one; a double-click
    /// inside the crop applies it.
    fn crop_pressed(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.photo_at(event.position) else {
            return;
        };
        let Some(CropFrame {
            photo: bounds,
            frame,
            whole,
        }) = self.crop_frame(&path, cx)
        else {
            return;
        };
        let Some(editing) = &mut self.editing else {
            return;
        };
        let geometry = editing.panel.read(cx).state().geometry();
        let on_screen = tools::rect_of(crop_over(bounds, &geometry));
        let at = (
            f64::from(event.position.x.as_f32()),
            f64::from(event.position.y.as_f32()),
        );
        let grip = crop::grip_at(&on_screen, at, HANDLE_REACH);
        if event.click_count >= 2 {
            editing.crop_drag = None;
            if grip == Grip::Inside {
                self.finish_crop(true, window, cx);
            }
            return;
        }
        editing.crop_drag = Some(CropDrag {
            grip,
            photo: path,
            start: crop::rect_of(&geometry, whole),
            from: in_frame(bounds, frame, event.position),
            pressed_at: event.position,
            moving: grip != Grip::Outside,
        });
        cx.notify();
    }

    /// The pointer moved while the crop is dragged: the crop follows it, as the crop tool's rules
    /// say, on whole pixels, keeping the aspect ratio picked, or with Shift its own shape, and
    /// with Alt resizing around its middle.
    fn crop_dragged(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Let go of outside the window, the button can come up without an event to say so.
        if event.pressed_button != Some(MouseButton::Left) {
            self.end_drag(window, cx);
            return;
        }
        let Some(drag) = self
            .editing
            .as_ref()
            .and_then(|editing| editing.crop_drag.as_ref())
        else {
            return;
        };
        let Some(CropFrame {
            photo: bounds,
            frame,
            whole,
        }) = self.crop_frame(&drag.photo, cx)
        else {
            return;
        };
        let moved = event.position - drag.pressed_at;
        let far = |length: Pixels| f64::from(length.as_f32().abs()) >= DRAW_AFTER;
        let moving = drag.moving || far(moved.x) || far(moved.y);
        if !moving {
            return;
        }
        let aspect = AppSettings::get(cx).crop_aspect;
        let portrait = drag.start.is_portrait();
        let frame_size = (f64::from(frame.0), f64::from(frame.1));
        // As small as handles a little apart on screen allow, and no larger than the frame.
        let per_point = frame_size.0 / f64::from(bounds.size.width.as_f32()).max(1.0);
        let limits = crop::Limits {
            frame: frame_size,
            least: (LEAST_CROP * per_point).min(frame_size.0.min(frame_size.1)),
            ratio: aspect.ratio(frame, portrait),
        };
        let modifiers = event.modifiers;
        let dragged = crop::dragged(
            drag.grip,
            &drag.start,
            drag.from,
            in_frame(bounds, frame, event.position),
            &limits,
            modifiers.shift,
            modifiers.alt,
        );
        // A move keeps the crop as it is, whatever ratio is kept.
        let whole_ratio = match drag.grip {
            Grip::Inside => None,
            _ => aspect.whole(frame, portrait),
        };
        let pixels = crop::snapped(&dragged, whole_ratio, frame);
        let Some(editing) = &mut self.editing else {
            return;
        };
        let geometry = crop::cropped_to(&editing.panel.read(cx).state().geometry(), pixels, whole);
        if let Some(drag) = &mut editing.crop_drag {
            drag.moving = true;
        }
        editing
            .panel
            .update(cx, |panel, cx| panel.set_geometry(geometry, cx));
        cx.notify();
    }

    /// The mouse wheel zooms around the pointer; two fingers on a touchpad pan. Neither does
    /// while the crop is chosen.
    fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if self.is_cropping() {
            return;
        }
        match event.delta {
            ScrollDelta::Lines(lines) => {
                if lines.y != 0.0 {
                    let anchor = self.local(event.position);
                    self.zoom(|state| state.zoom_wheel(lines.y, anchor), cx);
                }
            }
            ScrollDelta::Pixels(pixels) => {
                self.state.pan_by(pixels.x.as_f32(), pixels.y.as_f32());
                cx.notify();
            }
        }
    }

    /// A touchpad's pinch zooms around the pointer, where Windows reports it.
    fn pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        let anchor = self.local(event.position);
        self.zoom(|state| state.zoom_by(1.0 + event.delta, anchor), cx);
    }

    /// The picture a copy of a photo at the zoom's level is made from: its full one, or its
    /// fitted one when the photo is so small that it's the full one.
    fn full_source(&self, photo: &Photo) -> Option<Picture> {
        let Some(PictureSize::Full(side)) = self.state.picture_size_of(&photo.path) else {
            return None;
        };
        photo
            .full
            .clone()
            .or_else(|| photo.fitted.clone().filter(|fitted| fitted.side >= side))
    }

    /// Starts making what's needed next, unless it's under way. What the photos shown need comes
    /// first, each making one picture at a time. Then the pictures Fit would draw of their
    /// neighbors are made, those stepping heads for first, one at a time and only while nothing
    /// else is being made. Nothing starts while stepping passes photos by.
    fn update_loading(&mut self, cx: &mut Context<Self>) {
        // What's made may need grading, while editing.
        self.update_grading(cx);
        let wanted: Vec<Option<Wanted>> = self
            .shown
            .iter()
            .map(|photo| self.wanted_now(photo))
            .collect();
        // What the photos shown no longer need gives way, as a copy at a zoom left behind.
        let shown = &self.shown;
        self.loads.retain(|load| {
            shown
                .iter()
                .position(|photo| photo.path == load.path)
                .is_none_or(|at| wanted[at] == Some(load.wanted))
        });
        if self.step_settle.is_some() {
            return;
        }
        let mut busy = false;
        for (at, wanted) in wanted.into_iter().enumerate() {
            let Some(wanted) = wanted else {
                continue;
            };
            busy = true;
            let path = self.shown[at].path.clone();
            if !self.loads.iter().any(|load| load.path == path) {
                self.start(path, wanted, cx);
            }
        }
        if busy || !self.loads.is_empty() {
            return;
        }
        for (path, photos) in self.neighbor_paths() {
            if let Some(wanted) = self.wanted_ahead(&path, photos) {
                if !self.neighbors.iter().any(|neighbor| neighbor.path == path) {
                    self.neighbors.push(Photo::new(path.clone()));
                }
                self.start(path, wanted, cx);
                return;
            }
        }
    }

    /// What to make next for a photo shown, if it can be made now. A copy at the zoom's level
    /// waits for the zoom to keep still.
    fn wanted_now(&self, photo: &Photo) -> Option<Wanted> {
        if photo.error.is_some() {
            return None;
        }
        let wanted = pictures::wanted(&self.state, &photo.path, photo.have())?;
        let made = photo.loaded == Some(wanted);
        let unsettled = matches!(wanted, Wanted::Scaled(_)) && !self.zoom_settled;
        (!made && !unsettled).then_some(wanted)
    }

    /// What to make next for the neighbor at `path`, one of `photos` shown together.
    fn wanted_ahead(&self, path: &Path, photos: usize) -> Option<Wanted> {
        let Some(neighbor) = self.neighbors.iter().find(|neighbor| neighbor.path == path) else {
            return Some(Wanted::First);
        };
        if neighbor.error.is_some() {
            return None;
        }
        let fitted = neighbor.fitted.as_ref().map(|picture| picture.side);
        pictures::wanted_ahead(&self.state, photos, neighbor.dimensions, fitted)
            .filter(|&wanted| neighbor.loaded != Some(wanted))
    }

    /// Starts making `wanted` of the photo at `path`, in the background.
    fn start(&mut self, path: PathBuf, wanted: Wanted, cx: &mut Context<Self>) {
        let make = match wanted {
            Wanted::First => {
                let (path, cap) = (path.clone(), self.preview_cap);
                cx.background_spawn(
                    async move { pictures::load_first(&path, cap).map(Made::First) },
                )
            }
            Wanted::Fitted(side) | Wanted::Full(side) => {
                let path = path.clone();
                cx.background_spawn(
                    async move { pictures::load_sized(&path, side).map(Made::Picture) },
                )
            }
            Wanted::Scaled(side) => {
                let source = self
                    .shown
                    .iter()
                    .find(|photo| photo.path == path)
                    .and_then(|photo| self.full_source(photo));
                let Some(source) = source else {
                    return;
                };
                cx.background_spawn(async move {
                    pictures::shrink(&source, side)
                        .map(Made::Picture)
                        .ok_or_else(|| SharedString::from("the picture couldn't be shrunk"))
                })
            }
        };
        let task = cx.spawn({
            let path = path.clone();
            async move |viewer, cx| {
                let made = make.await;
                let _ = viewer.update(cx, |viewer, cx| viewer.loaded(&path, wanted, made, cx));
            }
        });
        #[cfg(test)]
        self.started.push((path.clone(), wanted));
        self.loads.push(Load {
            path,
            wanted,
            _task: task,
        });
    }

    /// Takes what a load made, for a photo shown or a neighbor. A photo stepped past gets
    /// nothing: its result is dropped.
    fn loaded(
        &mut self,
        path: &Path,
        wanted: Wanted,
        made: Result<Made, SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.loads
            .retain(|load| load.path != path || load.wanted != wanted);
        if let Some(at) = self.shown.iter().position(|photo| photo.path == path) {
            self.made(at, wanted, made);
        } else if let Some(neighbor) = self
            .neighbors
            .iter_mut()
            .find(|neighbor| neighbor.path == path)
        {
            neighbor.take_ahead(wanted, made);
        }
        self.update_loading(cx);
        cx.notify();
    }

    /// Takes what was made of the photo shown at `at`.
    fn made(&mut self, at: usize, wanted: Wanted, made: Result<Made, SharedString>) {
        let photo = &mut self.shown[at];
        photo.loaded = Some(wanted);
        match made {
            Ok(Made::First(first)) => {
                let (width, height) = first.size;
                self.state.set_dimensions(&photo.path, width, height);
                if self.state.size_of(&photo.path).is_none() {
                    // Without a size there's nothing to fit, and asking again would read the same.
                    photo.error = Some("the photo has no size".into());
                    self.state.set_unreadable(&photo.path);
                } else {
                    photo.dimensions = Some(first.size);
                    if let Some(picture) = first.picture {
                        photo.fitted = Some(picture);
                    }
                }
            }
            Ok(Made::Picture(picture)) => {
                match wanted {
                    Wanted::First | Wanted::Fitted(_) => photo.fitted = Some(picture),
                    Wanted::Full(_) => photo.full = Some(picture),
                    Wanted::Scaled(_) => photo.scaled = Some(picture),
                }
                self.prune();
            }
            Err(error) if wanted == Wanted::First || !photo.has_picture() => {
                photo.error = Some(error);
                if wanted == Wanted::First {
                    self.state.set_unreadable(&photo.path);
                }
            }
            // What's shown stays: better than nothing.
            Err(_) => {}
        }
        self.check_arrived();
    }

    /// Lets go of the pictures the zoom no longer needs: the full ones and their copies back at
    /// Fit, and a copy once the full picture is drawn as it is.
    fn prune(&mut self) {
        for photo in &mut self.shown {
            let dropped = match self.state.picture_size_of(&photo.path) {
                Some(PictureSize::Fitted(_)) => {
                    let full = photo.full.take().is_some();
                    let scaled = photo.scaled.take().is_some();
                    full || scaled
                }
                Some(PictureSize::Full(_)) => {
                    let full = photo.full.as_ref().map(|full| u64::from(full.side));
                    match (full, self.state.drawn_side_of(&photo.path)) {
                        (Some(full), Some(drawn)) if full <= u64::from(drawn) * 2 => {
                            photo.scaled.take().is_some()
                        }
                        _ => false,
                    }
                }
                None => false,
            };
            // What was let go can be made again when it's needed again.
            if dropped {
                photo.loaded = None;
            }
        }
        self.prune_graded();
    }

    /// Shows "Loading…" once the photos have gone without pictures for a while, in place of the
    /// last photos'.
    fn start_loading_notice(&mut self, cx: &mut Context<Self>) {
        self.show_loading = false;
        self.loading_notice = Some(cx.spawn(async move |viewer, cx| {
            cx.background_executor().timer(LOADING_NOTICE_DELAY).await;
            let _ = viewer.update(cx, |viewer, cx| {
                viewer.show_loading = true;
                viewer.stale = None;
                viewer.wait_for_sharp = false;
                cx.notify();
            });
        }));
    }

    /// Takes where the pane is and the display's scale, measured as it's drawn. A new size can
    /// need other pictures, which are made once the size settles.
    fn measure(&mut self, pane: Bounds<Pixels>, scale: f32, cx: &mut Context<Self>) {
        let first = self.pane.is_none();
        let resized = self
            .pane
            .is_none_or(|(before, before_scale)| before.size != pane.size || before_scale != scale);
        self.pane = Some((pane, scale));
        if !resized {
            return;
        }
        let (width, height) = (pane.size.width.as_f32(), pane.size.height.as_f32());
        self.state.resize(width, height, scale);
        self.preview_cap = ((width.max(height) * scale).ceil() as u32).max(1);
        self.prune();
        if first || !self.has_picture() {
            self.resize_settle = None;
            self.update_loading(cx);
        } else {
            self.resize_settle = Some(cx.spawn(async move |viewer, cx| {
                cx.background_executor().timer(RESIZE_SETTLE_DELAY).await;
                let _ = viewer.update(cx, |viewer, cx| viewer.update_loading(cx));
            }));
        }
        cx.notify();
    }

    /// The pictures to draw, and where in the pane: the photos', or else the last photos'.
    fn drawing(&self) -> Vec<PlacedPicture> {
        match &self.stale {
            Some(stale) => stale.pictures.clone(),
            None => self.placed_pictures(),
        }
    }

    /// The picture of each photo shown to draw at the zoom, in its cell: as the edit shows it,
    /// graded, turned and cropped, while editing. Until one is made, a photo graded but neither
    /// turned nor cropped shows as it is, and one in a frame of another shape stays as the last
    /// frame drew it.
    fn placed_pictures(&self) -> Vec<PlacedPicture> {
        let edited = self
            .editing
            .as_ref()
            .filter(|editing| editing.seen.changes())
            .map(|editing| editing.seen.showing.geometry);
        self.shown
            .iter()
            .zip(self.state.cells())
            .filter_map(|(photo, cell)| {
                let (picture, at) = self.current(photo)?;
                let picture = match edited {
                    None => picture,
                    Some(geometry) => match self.edited_picture(photo) {
                        Some(made) => made,
                        None if geometry.is_identity() => picture,
                        None => {
                            return self
                                .last_drawing
                                .iter()
                                .find(|placed| placed.photo == photo.path)
                                .cloned();
                        }
                    },
                };
                Some(PlacedPicture {
                    photo: photo.path.clone(),
                    image: picture.image.clone(),
                    bounds: ImageBounds {
                        left: cell.left + at.left,
                        top: cell.top + at.top,
                        ..at
                    },
                    cell,
                })
            })
            .collect()
    }

    /// What's on screen, to keep there through a step until the next photos have pictures.
    fn on_screen(&self) -> Option<Stale> {
        if let Some(stale) = &self.stale {
            return Some(stale.clone());
        }
        let pictures = self.placed_pictures();
        (!pictures.is_empty()).then(|| Stale {
            pictures,
            names: self.names(),
        })
    }

    /// The crop over each photo shown that can be, while the crop is chosen, in the window, with
    /// the pane at `pane` on a display of `scale`.
    fn crop_overlays(&self, pane: Bounds<Pixels>, scale: f32, cx: &App) -> Vec<CropOverlay> {
        let Some(editing) = self
            .editing
            .as_ref()
            .filter(|editing| editing.seen.cropping)
        else {
            return Vec::new();
        };
        let geometry = editing.panel.read(cx).state().geometry();
        let thirds = editing.crop_drag.as_ref().is_some_and(|drag| drag.moving);
        self.shown
            .iter()
            .zip(self.state.cells())
            .filter(|(photo, _)| photo.error.is_none())
            .filter_map(|(photo, cell)| {
                let at = self.state.bounds_of(&photo.path)?;
                let bounds = ImageBounds {
                    left: cell.left + at.left,
                    top: cell.top + at.top,
                    ..at
                };
                let photo = placed(pane, bounds, scale);
                Some(CropOverlay {
                    cell: cell_in(pane, cell),
                    photo,
                    crop: crop_over(photo, &geometry),
                    thirds,
                })
            })
            .collect()
    }

    /// The pointer's shape while the crop is dragged, wherever it goes.
    fn crop_drag_cursor(&self) -> Option<CursorStyle> {
        let drag = self.editing.as_ref()?.crop_drag.as_ref()?;
        drag.moving.then(|| tools::cursor_for(drag.grip, true))
    }

    /// Makes the picture of the selection over each photo shown that has none of it as it is now:
    /// its area, feathered as the retouch tools' Feather says, filled with the accent, turned as
    /// the photo is. Those of a selection gone, of another feather or turn, or of a photo no
    /// longer shown go.
    fn update_selection_pictures(&mut self, cx: &App) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let feather = editing.panel.read(cx).tool_feather();
        let turn = editing.seen.showing.geometry.turn;
        let color = selection_color(cx.theme().primary);
        let version = editing.selection.version();
        let area = editing
            .selection
            .area(feather)
            .filter(|_| editing.seen.retouching.is_some());
        let shown = &self.shown;
        let (kept, gone): (Vec<SelectionPicture>, Vec<SelectionPicture>) =
            mem::take(&mut editing.selection_pictures)
                .into_iter()
                .partition(|picture| {
                    area.is_some()
                        && picture.version == version
                        && picture.feather == feather
                        && picture.color == color
                        && picture.turn == turn
                        && shown.iter().any(|photo| photo.path == picture.photo)
                });
        editing.selection_pictures = kept;
        if let Some(area) = &area {
            for photo in shown.iter().filter(|photo| photo.error.is_none()) {
                let made = editing.selection_pictures.iter();
                if made.clone().any(|picture| picture.photo == photo.path) {
                    continue;
                }
                let Some(whole) = self.state.size_of(&photo.path) else {
                    continue;
                };
                if let Some((image, upright)) = selection_picture(area, whole, turn, color) {
                    editing.selection_pictures.push(SelectionPicture {
                        photo: photo.path.clone(),
                        version,
                        feather,
                        color,
                        turn,
                        image,
                        upright,
                    });
                }
            }
        }
        self.retired
            .extend(gone.into_iter().map(|picture| picture.image));
    }

    /// Makes the pictures of the areas marked over each photo shown that has none of them as they
    /// are: of the layer the pointer is on, tinted with its edge outlined, while the crop isn't
    /// chosen; and while a retouch tool is open, of what the wand picked of the retouch picked in
    /// the panel and of the areas waiting for their fills. All are white, turned as the photo is.
    /// Those no longer wanted, of an area changed, of another turn, or of a photo no longer shown
    /// go.
    fn update_veils(&mut self, cx: &App) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let panel = editing.panel.read(cx);
        let retouches: Vec<&Retouch> = (panel.state().layers().iter())
            .flat_map(|layer| &layer.retouches)
            .collect();
        let tinted = editing.tinted(panel.state());
        let retouching = editing.seen.retouching.is_some();
        let picked = panel.picked_retouch().filter(|_| retouching);
        let turn = editing.seen.showing.geometry.turn;
        let fills = &editing.fills;
        let wanted = |photo: &Path, retouch: u64, whole: bool| {
            if whole {
                return tinted.contains(&retouch);
            }
            picked == Some(retouch)
                || retouching
                    && fills
                        .iter()
                        .any(|fill| fill.photo == photo && fill.retouch == retouch && !fill.shown)
        };
        let shown: Vec<&Photo> = self
            .shown
            .iter()
            .filter(|photo| photo.error.is_none())
            .collect();
        let shapes_of = |id: u64| {
            retouches
                .iter()
                .find(|retouch| retouch.id == id)
                .map(|retouch| &retouch.area.shapes)
        };
        let (kept, gone): (Vec<Veil>, Vec<Veil>) =
            mem::take(&mut editing.veils).into_iter().partition(|veil| {
                veil.turn == turn
                    && shown.iter().any(|photo| photo.path == veil.photo)
                    && wanted(&veil.photo, veil.retouch, veil.tinted)
                    && shapes_of(veil.retouch) == Some(&veil.shapes)
            });
        let mut veils = kept;
        for photo in &shown {
            let Some(whole) = self.state.size_of(&photo.path) else {
                continue;
            };
            for retouch in &retouches {
                for tinted in [true, false] {
                    let made = veils.iter().any(|veil| {
                        veil.photo == photo.path
                            && veil.retouch == retouch.id
                            && veil.tinted == tinted
                    });
                    if made || !wanted(&photo.path, retouch.id, tinted) {
                        continue;
                    }
                    let picture = if tinted {
                        tint_picture(&retouch.area.shapes, whole, turn)
                    } else {
                        wand_picked_picture(&retouch.area.shapes, whole, turn)
                    };
                    if let Some((image, upright)) = picture {
                        veils.push(Veil {
                            photo: photo.path.clone(),
                            retouch: retouch.id,
                            tinted,
                            shapes: retouch.area.shapes.clone(),
                            turn,
                            image,
                            upright,
                        });
                    }
                }
            }
        }
        editing.veils = veils;
        self.retired.extend(gone.into_iter().map(|veil| veil.image));
    }

    /// What's drawn over each photo shown, in the window with the pane at `pane`, while the crop
    /// isn't chosen: the area of the layer the pointer is on, tinted, and while a retouch tool is
    /// open, the selection, filled and its lassos outlined, the lasso or stroke being drawn, the
    /// retouch picked in the panel, the areas waiting for their fills, shimmering, what the wand
    /// picked of either in white, and a brush's circle where the pointer is.
    fn retouch_overlays(&self, pane: Bounds<Pixels>, cx: &App) -> Vec<RetouchOverlay> {
        let Some(editing) = self
            .editing
            .as_ref()
            .filter(|editing| !editing.seen.cropping)
        else {
            return Vec::new();
        };
        let panel = editing.panel.read(cx);
        let state = panel.state();
        let retouching = editing.seen.retouching.is_some();
        let tinted = editing.tinted(state);
        if !retouching && tinted.is_empty() {
            return Vec::new();
        }
        let brush = panel.brush_radius();
        let marked = panel.picked_retouch().and_then(|id| state.retouch(id));
        let geometry = editing.seen.showing.geometry;
        let shimmer = 0.2 + 0.12 * (editing.shimmer as f32 * 0.5).sin();
        self.shown
            .iter()
            .zip(self.state.cells())
            .filter(|(photo, _)| photo.error.is_none())
            .filter_map(|(photo, cell)| {
                let frame = self.frame_bounds(&photo.path)?;
                let whole = self.state.size_of(&photo.path)?;
                let drawn = drawn(frame);
                let clip = frame.intersect(&cell_in(pane, cell));
                // Where a picture of the rectangle `upright` of the photo is drawn.
                let placed_at = |[left, top, right, bottom]: [f32; 4]| {
                    let corners = [[left, top], [right, top], [right, bottom], [left, bottom]]
                        .map(|corner| selection::drawn_at(drawn, &geometry, corner));
                    let xs = corners.map(|(x, _)| x);
                    let ys = corners.map(|(_, y)| y);
                    let least = |values: [f64; 4]| values.into_iter().fold(f64::MAX, f64::min);
                    let most = |values: [f64; 4]| values.into_iter().fold(f64::MIN, f64::max);
                    Bounds::from_corners(
                        window_point((least(xs), least(ys))),
                        window_point((most(xs), most(ys))),
                    )
                };
                let veiled = |veil: &&Veil| veil.photo == photo.path && veil.turn == geometry.turn;
                let tints: Vec<_> = editing
                    .veils
                    .iter()
                    .filter(veiled)
                    .filter(|veil| veil.tinted && tinted.contains(&veil.retouch))
                    .map(|veil| (veil.image.clone(), placed_at(veil.upright)))
                    .collect();
                if !retouching {
                    return Some(RetouchOverlay {
                        clip,
                        tints,
                        ..RetouchOverlay::default()
                    });
                }
                let on_screen = |points: &[[f32; 2]]| -> Vec<Point<Pixels>> {
                    points
                        .iter()
                        .map(|&at| window_point(selection::drawn_at(drawn, &geometry, at)))
                        .collect()
                };
                let across = |radius: f32| {
                    px((2.0 * brush_on_screen(radius, whole, drawn, &geometry)) as f32)
                };
                // What the wand picked has no lines: its pictures show it.
                let shown = |shape: &Shape| match shape {
                    Shape::Lasso(points) => Some(tools::Drawn::Lasso(on_screen(points))),
                    Shape::Stroke { points, radius } => {
                        Some(tools::Drawn::Stroke(on_screen(points), across(*radius)))
                    }
                    Shape::Bitmap { .. } | Shape::Group(_) => None,
                };
                // A group's shapes are drawn each as it is.
                let shapes = |area: &Area, added: bool| -> Vec<tools::Drawn> {
                    area.shapes
                        .iter()
                        .filter(|(op, _)| !added || *op == Op::Add)
                        .flat_map(|(_, shape)| shape.leaves())
                        .filter_map(shown)
                        .collect()
                };
                let fill = editing
                    .selection_pictures
                    .iter()
                    .find(|picture| picture.photo == photo.path)
                    .map(|picture| (picture.image.clone(), placed_at(picture.upright)));
                let waiting_retouches: Vec<&Retouch> = editing
                    .fills
                    .iter()
                    .filter(|fill| fill.photo == photo.path && !fill.shown)
                    .filter_map(|fill| state.retouch(fill.retouch))
                    .collect();
                let waiting = waiting_retouches
                    .iter()
                    .flat_map(|retouch| shapes(&retouch.area, true))
                    .collect();
                let veils = editing
                    .veils
                    .iter()
                    .filter(veiled)
                    .filter(|veil| {
                        !veil.tinted
                            && (marked.is_some_and(|retouch| retouch.id == veil.retouch)
                                || waiting_retouches
                                    .iter()
                                    .any(|retouch| retouch.id == veil.retouch))
                    })
                    .map(|veil| (veil.image.clone(), placed_at(veil.upright)))
                    .collect();
                let outlines = editing
                    .selection
                    .shapes()
                    .iter()
                    .flat_map(|(_, shape)| shape.leaves())
                    .filter_map(shown)
                    .collect();
                let drawing = editing
                    .selection
                    .drawing()
                    .map(|(points, pen, _)| match pen {
                        Pen::Lasso => tools::Drawn::Lasso(on_screen(points)),
                        Pen::Brush { radius } => {
                            tools::Drawn::Stroke(on_screen(points), across(radius))
                        }
                    });
                // The brush where the pointer is, over this photo.
                let brush = self
                    .pointer
                    .filter(|pointer| clip.contains(pointer))
                    .map(|pointer| (pointer, across(brush) / 2.));
                Some(RetouchOverlay {
                    clip,
                    veils,
                    tints,
                    fill,
                    outlines,
                    drawing,
                    marked: marked.map_or_else(Vec::new, |retouch| shapes(&retouch.area, false)),
                    waiting,
                    shimmer,
                    brush,
                })
            })
            .collect()
    }

    /// The pins of the active layer's retouches over each photo shown, while the Lasso, the Brush
    /// or the Wand is open, not Heal, whose clicks would land on them over the spots healed: a
    /// numbered circle at the middle of the part of each retouch's area in its frame, by its
    /// number in the layer, from 1, the first made, as its row and settings in the panel say. The
    /// retouch picked has its pin in the accent, one whose area is tinted in white, and those of
    /// a hidden layer are faint. A press on one picks its retouch, rather than beginning a
    /// selection there, unless Space is held, and the pointer on one tints its area and marks its
    /// row.
    fn render_pins(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let Some(editing) = self.editing.as_ref().filter(|editing| {
            editing
                .seen
                .retouching
                .is_some_and(|tool| tool != Tool::Heal)
        }) else {
            return Vec::new();
        };
        let Some((pane, _)) = self.pane else {
            return Vec::new();
        };
        let panel = editing.panel.read(cx);
        let state = panel.state();
        let Some(layer) = state.active_layer().and_then(|id| state.layer(id)) else {
            return Vec::new();
        };
        let picked = panel.picked_retouch();
        let tinted = editing.tinted(state);
        let geometry = editing.seen.showing.geometry;
        let theme = cx.theme();
        let pin = |number: usize, retouch: &Retouch, middle: Point<Pixels>| {
            let id = retouch.id;
            let mut label = format!("{number} · {}", edit::retouch_label(retouch));
            if layer.hidden {
                label.push_str(" (hidden)");
            }
            let label = SharedString::from(label);
            let tooltip = label.clone();
            let half = px(PIN_SIDE / 2.);
            div()
                .id(("retouch-pin", id))
                .test_support()
                .aria_label(label)
                .absolute()
                .left(middle.x - pane.left() - half)
                .top(middle.y - pane.top() - half)
                .size(px(PIN_SIDE))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(white())
                .shadow_sm()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .map(|pin| {
                    if picked == Some(id) {
                        pin.bg(theme.primary).text_color(theme.primary_foreground)
                    } else if tinted.contains(&id) {
                        pin.bg(white()).text_color(black())
                    } else {
                        pin.bg(black().opacity(0.7)).text_color(white())
                    }
                })
                .when(layer.hidden, |pin| pin.opacity(0.55))
                .cursor_pointer()
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .on_hover(cx.listener(move |viewer, hovered: &bool, _, cx| {
                    viewer.pin_hovered(id, *hovered, cx);
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |viewer, _: &MouseDownEvent, window, cx| {
                        // With Space held, a drag pans, as anywhere over the photo.
                        if viewer.space {
                            return;
                        }
                        // Not a selection begun on the photo under it.
                        cx.stop_propagation();
                        viewer.pin_pressed(id, window, cx);
                    }),
                )
                .child(number.to_string())
        };
        self.shown
            .iter()
            .zip(self.state.cells())
            .enumerate()
            .filter(|(_, (photo, _))| photo.error.is_none())
            .filter_map(|(at, (photo, cell))| {
                let frame = self.frame_bounds(&photo.path)?;
                let whole = self.state.size_of(&photo.path)?;
                let clip = frame.intersect(&cell_in(pane, cell));
                let places = pin_places(&layer.retouches, whole, drawn(frame), &geometry, clip);
                // Each photo's pins in a box of their own, as their ids are the same.
                let pins = div()
                    .id(("viewer-pins", at))
                    .test_support()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .children(
                        places
                            .into_iter()
                            .map(|(number, retouch, middle)| pin(number, retouch, middle)),
                    );
                Some(pins.into_any_element())
            })
            .collect()
    }

    /// The pointer went onto the pin of the retouch numbered `id`, with `hovered`, or off it: its
    /// area is tinted, and its row in the panel marked, while it's on it. Going from one pin to
    /// the next, the two come in either order. A lasso drawn over a pin takes nothing from it.
    fn pin_hovered(&mut self, id: u64, hovered: bool, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let now = if hovered && !editing.selection.is_drawing() {
            Some(id)
        } else if !hovered && editing.pin_hovered == Some(id) {
            None
        } else {
            return;
        };
        if editing.pin_hovered != now {
            editing.pin_hovered = now;
            editing
                .panel
                .update(cx, |panel, cx| panel.set_pin_hovered(now, cx));
            cx.notify();
        }
    }

    /// A press on the pin of the retouch numbered `id` picks it, its settings showing in the
    /// panel.
    fn pin_pressed(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else {
            return;
        };
        editing
            .panel
            .update(cx, |panel, cx| panel.select_retouch(id, window, cx));
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// The bar of what can be done with the selection, beside it, kept inside the pane: Remove,
    /// Blur, Pixelate and Adjust, which make a retouch of it in the active layer, with a retouch
    /// picked, Add to and Take from, which add it to its area or take it away, and a button that
    /// drops it.
    fn render_action_bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let editing = self
            .editing
            .as_ref()
            .filter(|editing| editing.seen.retouching.is_some())?;
        let selection = &editing.selection;
        if selection.is_empty() || selection.is_drawing() {
            return None;
        }
        let (pane, _) = self.pane?;
        let on = editing
            .selected_on
            .as_deref()
            .filter(|path| self.shown.iter().any(|photo| photo.path == *path))
            .unwrap_or(self.state.path());
        let drawn = self.drawn_of(on)?;
        let whole = self.state.size_of(on)?;
        let geometry = editing.seen.showing.geometry;
        // How far each shape reaches past its points: a stroke, as wide as its brush. What the
        // wand picked reaches the corners of its rectangle.
        let leaves = selection
            .shapes()
            .iter()
            .flat_map(|(_, shape)| shape.leaves());
        let points = leaves.flat_map(|shape| {
            let reach = match shape {
                Shape::Stroke { radius, .. } => brush_on_screen(*radius, whole, drawn, &geometry),
                _ => 0.0,
            };
            let corners = shape.bitmap_bounds().map(|[left, top, right, bottom]| {
                [[left, top], [right, top], [right, bottom], [left, bottom]]
            });
            shape
                .points()
                .iter()
                .copied()
                .chain(corners.into_iter().flatten())
                .map(move |at| (selection::drawn_at(drawn, &geometry, at), reach))
        });
        let (mut least, mut most) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
        for ((x, y), reach) in points {
            least = (least.0.min(x - reach), least.1.min(y - reach));
            most = (most.0.max(x + reach), most.1.max(y + reach));
        }
        // Under the selection, or over it where there's no room under it, inside the pane, as
        // large as it was last drawn.
        let size = editing.bar_size.unwrap_or(BAR_SIZE);
        let (left, top) = (
            f64::from(pane.left().as_f32()),
            f64::from(pane.top().as_f32()),
        );
        let (width, height) = (
            f64::from(pane.size.width.as_f32()),
            f64::from(pane.size.height.as_f32()),
        );
        let fit = |at: f64, length: f64, room: f64| at.min(room - length - BAR_GAP).max(BAR_GAP);
        let below = most.1 - top + BAR_GAP;
        let y = if below + size.1 <= height - BAR_GAP {
            below
        } else {
            least.1 - top - BAR_GAP - size.1
        };
        let (x, y) = (fit(least.0 - left, size.0, width), fit(y, size.1, height));
        let theme = cx.theme();
        let act = |id: &'static str, label: &'static str, command: &'static str, kind: Kind| {
            Button::new(id)
                .label(label)
                .small()
                .tooltip(commands::tooltip(command))
                .on_click(cx.listener(move |viewer, _: &ClickEvent, window, cx| {
                    viewer.retouch_selection(kind.clone(), window, cx);
                }))
        };
        // With a retouch picked, what reshapes it, by its number, as its pin says: the pointer on
        // either tints its area.
        let picked = editing.panel.read(cx).picked_number();
        let reshape = |id: &'static str, icon: Lucide, op: Op, (retouch, number): (u64, usize)| {
            let (label, tooltip) = match op {
                Op::Add => (
                    format!("Add to {number}"),
                    format!("Add the selection to retouch {number}"),
                ),
                Op::Subtract => (
                    format!("Take from {number}"),
                    format!("Take the selection away from retouch {number}"),
                ),
            };
            div()
                .id(SharedString::from(format!("{id}-hover")))
                .on_hover(cx.listener(move |viewer, hovered: &bool, _, cx| {
                    viewer.bar_hovered(retouch, *hovered, cx);
                }))
                .child(
                    Button::new(id)
                        .icon(icon)
                        .label(label)
                        .ghost()
                        .small()
                        .tooltip(tooltip)
                        .on_click(cx.listener(move |viewer, _: &ClickEvent, window, cx| {
                            viewer.reshape_selection(retouch, op, window, cx);
                        })),
                )
        };
        let reshaping = picked.map(|picked| {
            h_flex()
                .gap_1()
                .pl_1()
                .border_l_1()
                .border_color(theme.border)
                .child(reshape("retouch-add-to", Lucide::Plus, Op::Add, picked))
                .child(reshape(
                    "retouch-take-from",
                    Lucide::Minus,
                    Op::Subtract,
                    picked,
                ))
        });
        // Measured as it's drawn, for where it goes next.
        let viewer = cx.entity();
        let measure = canvas(
            move |bounds, _, cx| {
                let size = (
                    f64::from(bounds.size.width.as_f32()),
                    f64::from(bounds.size.height.as_f32()),
                );
                viewer.update(cx, |viewer, cx| viewer.measured_bar(size, cx));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let bar = h_flex()
            .id("retouch-bar")
            .test_support()
            .absolute()
            .left(px(x as f32))
            .top(px(y as f32))
            .flex_none()
            .whitespace_nowrap()
            .gap_1()
            .p_1()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow_md()
            // The press stops here: on the pane it would begin a lasso.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(measure)
            .child(
                // Filling as the tool's Fill with says once it's clicked.
                Button::new("retouch-remove")
                    .label("Remove")
                    .small()
                    .primary()
                    .tooltip(commands::tooltip("Remove Selection"))
                    .on_click(cx.listener(|viewer, _: &ClickEvent, window, cx| {
                        let remove = new_remove(viewer.retouch_tool(), cx);
                        viewer.retouch_selection(remove, window, cx);
                    })),
            )
            .child(
                act(
                    "retouch-blur",
                    "Blur",
                    "Blur Selection",
                    Kind::Blur { amount: BLUR_START },
                )
                .ghost(),
            )
            .child(
                act(
                    "retouch-pixelate",
                    "Pixelate",
                    "Pixelate Selection",
                    Kind::Pixelate {
                        size: PIXELATE_START,
                    },
                )
                .ghost(),
            )
            .child(
                act(
                    "retouch-adjust",
                    "Adjust",
                    "Adjust Selection",
                    Kind::Adjust(Box::default()),
                )
                .ghost(),
            )
            .children(reshaping)
            .child(
                Button::new("retouch-close")
                    .icon(IconName::Close)
                    .ghost()
                    .small()
                    .tooltip(commands::tooltip("Drop Selection"))
                    .on_click(cx.listener(|viewer, _: &ClickEvent, window, cx| {
                        viewer.drop_selection(window, cx);
                        window.focus(&viewer.focus_handle, cx);
                    })),
            );
        Some(bar.into_any_element())
    }

    /// The action bar was drawn `size` large, in logical pixels: it's placed by it from the next
    /// frame on.
    fn measured_bar(&mut self, size: (f64, f64), cx: &mut Context<Self>) {
        if let Some(editing) = &mut self.editing
            && editing.bar_size != Some(size)
        {
            editing.bar_size = Some(size);
            cx.notify();
        }
    }

    /// The pointer went onto Add to or Take from of the action bar, for the layer of the retouch
    /// numbered `id`, with `hovered`, or off it: its area is tinted while it's on it.
    fn bar_hovered(&mut self, id: u64, hovered: bool, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let now = if hovered {
            Some(id)
        } else if editing.bar_hovered == Some(id) {
            None
        } else {
            return;
        };
        if editing.bar_hovered != now {
            editing.bar_hovered = now;
            cx.notify();
        }
    }

    /// The name of each photo shown with its cell, when there's more than one.
    fn names(&self) -> Vec<(Cell, SharedString)> {
        if self.shown.len() < 2 {
            return Vec::new();
        }
        self.shown
            .iter()
            .zip(self.state.cells())
            .map(|(photo, cell)| (cell, file_name(&photo.path).into()))
            .collect()
    }

    /// A photo's picture to draw at the zoom, and where in its cell: the sharpest that doesn't
    /// shimmer.
    fn current<'a>(&self, photo: &'a Photo) -> Option<(&'a Picture, ImageBounds)> {
        let bounds = self.state.bounds_of(&photo.path)?;
        let drawn = self.state.drawn_side_of(&photo.path)?;
        let pictures = [&photo.scaled, &photo.full, &photo.fitted];
        let sides = pictures.map(|picture| picture.as_ref().map(|picture| picture.side));
        let best = pictures[pictures::best(drawn, &sides)?].as_ref()?;
        Some((best, bounds))
    }

    /// Notes the pictures this frame draws, and where, and gives back those the last frame drew
    /// that it doesn't: their copies on the GPU can go.
    fn swap_drawn(&mut self, now: &[PlacedPicture]) -> Vec<Arc<RenderImage>> {
        #[cfg(test)]
        self.drawn_log
            .extend(now.iter().map(|placed| placed.image.id));
        self.last_drawing = now.to_vec();
        let now: Vec<Arc<RenderImage>> = now.iter().map(|picture| picture.image.clone()).collect();
        let before = mem::replace(&mut self.drawn, now);
        before
            .into_iter()
            .filter(|old| !self.drawn.iter().any(|new| new.id == old.id))
            .collect()
    }

    /// The photo open, among those shown.
    #[cfg(test)]
    fn open_photo(&self) -> Option<&Photo> {
        self.shown
            .iter()
            .find(|photo| photo.path == self.state.path())
    }

    /// The picture of the photo open, for a test.
    #[cfg(test)]
    pub fn picture(&self) -> Option<Arc<RenderImage>> {
        self.current(self.open_photo()?)
            .map(|(picture, _)| picture.image.clone())
    }

    /// The picture the photo open is drawn with, as the edit shows it while editing, for a test.
    #[cfg(test)]
    pub fn drawn_picture(&self) -> Option<Arc<RenderImage>> {
        let open = self.state.path();
        self.placed_pictures()
            .into_iter()
            .find(|placed| placed.photo == open)
            .map(|placed| placed.image)
    }

    /// The picture each photo shown is drawn with, as the edit shows it while editing, by file
    /// name, for a test.
    #[cfg(test)]
    pub fn drawn_pictures(&self) -> Vec<(String, Option<Arc<RenderImage>>)> {
        let placed = self.placed_pictures();
        self.shown
            .iter()
            .map(|photo| {
                let picture = placed
                    .iter()
                    .find(|placed| placed.photo == photo.path)
                    .map(|placed| placed.image.clone());
                (file_name(&photo.path), picture)
            })
            .collect()
    }

    /// The crop as the edit has it, while editing, for a test.
    #[cfg(test)]
    pub fn geometry(&self, cx: &App) -> Option<Geometry> {
        let editing = self.editing.as_ref()?;
        Some(editing.panel.read(cx).state().geometry())
    }

    /// Where the crop is over each photo shown while it's chosen, in the window, as the last
    /// frame drew it, for a test.
    #[cfg(test)]
    pub fn crops_on_screen(&self, cx: &App) -> Vec<Bounds<Pixels>> {
        let Some((pane, scale)) = self.pane else {
            return Vec::new();
        };
        self.crop_overlays(pane, scale, cx)
            .into_iter()
            .map(|overlay| overlay.crop)
            .collect()
    }

    /// The edit as the panel has it, while editing, for a test.
    #[cfg(test)]
    pub fn adjustments(&self, cx: &App) -> Option<Adjustments> {
        let editing = self.editing.as_ref()?;
        Some(editing.panel.read(cx).state().adjustments().clone())
    }

    /// Changes the edit as `change` does, which says whether it did, through the edit panel, which
    /// tells the viewer, as the retouch tools will, for a test.
    #[cfg(test)]
    pub fn change_edit(
        &mut self,
        change: impl FnOnce(&mut EditState) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editing) = &self.editing {
            editing
                .panel
                .update(cx, |panel, cx| panel.change(change, window, cx));
        }
    }

    /// Where the photo open is drawn in the window, its frame as the edit shows it, for a test.
    #[cfg(test)]
    pub fn photo_on_screen(&self) -> Option<Bounds<Pixels>> {
        self.frame_bounds(self.state.path())
    }

    /// Whether anything is selected, for a test.
    #[cfg(test)]
    pub fn has_selection(&self) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|editing| !editing.selection.is_empty())
    }

    /// The shapes selected, each added or taken away, in turn, for a test.
    #[cfg(test)]
    pub fn selected(&self) -> Vec<(Op, Shape)> {
        self.editing
            .as_ref()
            .map_or_else(Vec::new, |editing| editing.selection.shapes().to_vec())
    }

    /// The retouches whose areas are tinted over the photo open, by their numbers, once their
    /// pictures are made, for a test.
    #[cfg(test)]
    pub fn tinted(&self) -> Vec<u64> {
        let Some(editing) = self.editing.as_ref() else {
            return Vec::new();
        };
        let mut tinted: Vec<u64> = (editing.veils.iter())
            .filter(|veil| veil.tinted && veil.photo == self.state.path())
            .map(|veil| veil.retouch)
            .collect();
        tinted.sort_unstable();
        tinted
    }

    /// The active layer, by its number, for a test.
    #[cfg(test)]
    pub fn active_layer(&self, cx: &App) -> Option<u64> {
        let editing = self.editing.as_ref()?;
        editing.panel.read(cx).state().active_layer()
    }

    /// Whether what the wand picked of a retouch shows in white over a photo, for a test.
    #[cfg(test)]
    pub fn has_veils(&self) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|editing| editing.veils.iter().any(|veil| !veil.tinted))
    }

    /// The fills under way, each as its photo's file name and the number of its Remove, for a
    /// test.
    #[cfg(test)]
    pub fn fills_under_way(&self) -> Vec<(String, u64)> {
        self.editing.as_ref().map_or_else(Vec::new, |editing| {
            editing
                .fills
                .iter()
                .map(|fill| (file_name(&fill.photo), fill.retouch))
                .collect()
        })
    }

    /// Whether the looks' thumbnails are made, for a test.
    #[cfg(test)]
    pub fn has_look_thumbnails(&self, cx: &App) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|editing| editing.thumbnails.read(cx).are_made())
    }

    /// Whether the thumbnail of the look of My looks with the id `id` is made, for a test.
    #[cfg(test)]
    pub fn has_thumbnail_of_my_look(&self, id: u64, cx: &App) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|editing| editing.thumbnails.read(cx).mine(id).is_some())
    }

    /// The photo the looks' thumbnails were made of, for a test.
    #[cfg(test)]
    pub fn look_thumbnails_of(&self, cx: &App) -> Option<PathBuf> {
        let editing = self.editing.as_ref()?;
        editing.thumbnails.read(cx).made_of().map(Path::to_path_buf)
    }

    /// How wide the edit panel was last drawn, for a test.
    #[cfg(test)]
    pub fn panel_width(&self, cx: &App) -> Option<f32> {
        let editing = self.editing.as_ref()?;
        Some(editing.panel.read(cx).drawn_width())
    }

    /// Whether the edit panel has the photo's histogram, for a test.
    #[cfg(test)]
    pub fn has_histogram(&self, cx: &App) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|editing| editing.panel.read(cx).has_histogram())
    }

    /// The edit panel's color picker of the gradient map's color at `at`, for a test.
    #[cfg(test)]
    pub fn gradient_picker(
        &self,
        at: usize,
        cx: &App,
    ) -> Option<Entity<gpui_kit::component::color_picker::ColorPickerState>> {
        let editing = self.editing.as_ref()?;
        Some(editing.panel.read(cx).gradient_picker(at))
    }

    /// The longer sides of the pictures the viewer has of the photo open, for a test.
    #[cfg(test)]
    pub fn pictures(&self) -> Have {
        self.open_photo().map(Photo::have).unwrap_or_default()
    }

    /// Each photo shown, as its file name, the longer sides of its pictures and the picture it
    /// draws, for a test.
    #[cfg(test)]
    pub fn shown(&self) -> Vec<(String, Have, Option<Arc<RenderImage>>)> {
        self.shown
            .iter()
            .map(|photo| {
                let picture = self
                    .current(photo)
                    .map(|(picture, _)| picture.image.clone());
                (file_name(&photo.path), photo.have(), picture)
            })
            .collect()
    }

    #[cfg(test)]
    pub fn state(&self) -> &ViewerState {
        &self.state
    }

    /// Every load started so far, each as the photo's file name and what was made of it, such as
    /// `b.png First`, for a test.
    #[cfg(test)]
    pub fn loads_started(&self) -> Vec<String> {
        self.started
            .iter()
            .map(|(path, wanted)| format!("{} {wanted:?}", file_name(path)))
            .collect()
    }

    /// Every photo besides those shown that the viewer keeps pictures of, as its file name and
    /// its fitted picture: the ones next to those shown, those stepping heads for first, and then
    /// any other, for a test.
    #[cfg(test)]
    pub fn neighbors(&self) -> Vec<(String, Option<Arc<RenderImage>>)> {
        let order: Vec<PathBuf> = self
            .neighbor_paths()
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        let mut kept: Vec<&Photo> = self.neighbors.iter().collect();
        kept.sort_by_key(|neighbor| {
            order
                .iter()
                .position(|path| path == &neighbor.path)
                .unwrap_or(usize::MAX)
        });
        kept.into_iter()
            .map(|neighbor| {
                let picture = neighbor
                    .fitted
                    .as_ref()
                    .map(|picture| picture.image.clone());
                (file_name(&neighbor.path), picture)
            })
            .collect()
    }

    /// The toolbar: closing, stepping, Delete and Edit, how the viewer steps, and stepping by
    /// shot alone, the format shown; then the zoom and Full Screen. With `narrow`, the ways of
    /// stepping show their icons alone.
    fn render_toolbar(&self, narrow: bool, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let zoom = SharedString::from(self.state.scale().map(zoom_label).unwrap_or_default());
        let editing = self.editing.is_some();
        // The crop is chosen at Fit.
        let cropping = self.is_cropping();
        // Stepping by shot, the buttons that step say so.
        let by_shot = self.state.steps_by_shot();
        let stepping = |command: &'static str, by_shot_name: &str| {
            if by_shot {
                commands::tooltip_as(command, by_shot_name)
            } else {
                commands::tooltip(command)
            }
        };
        h_flex()
            .flex_none()
            .justify_between()
            .gap_1()
            .px_2()
            .py_1p5()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_1()
                    .child(tool_button(
                        "viewer-close",
                        IconName::Close,
                        "Close Photo",
                        true,
                        cx.listener(|viewer, _: &ClickEvent, window, cx| {
                            viewer.done_editing(Then::Close, window, cx);
                        }),
                    ))
                    .child(
                        tool_button(
                            "viewer-previous",
                            IconName::ChevronLeft,
                            "Previous Photo",
                            self.can_step(Step::Previous),
                            cx.listener(|viewer, _: &ClickEvent, window, cx| {
                                viewer.go_from_toolbar(Step::Previous, window, cx);
                            }),
                        )
                        .tooltip(stepping("Previous Photo", "Previous Shot")),
                    )
                    .child(
                        tool_button(
                            "viewer-next",
                            IconName::ChevronRight,
                            "Next Photo",
                            self.can_step(Step::Next),
                            cx.listener(|viewer, _: &ClickEvent, window, cx| {
                                viewer.go_from_toolbar(Step::Next, window, cx);
                            }),
                        )
                        .tooltip(stepping("Next Photo", "Next Shot")),
                    )
                    // Set apart from stepping, so a click that misses Next doesn't land on it.
                    .child(div().pl_3().child(tool_button(
                        "viewer-delete",
                        Lucide::Trash,
                        "Delete…",
                        self.can_delete() && !editing,
                        cx.listener(|viewer, _: &ClickEvent, window, cx| {
                            viewer.delete_shown(window, cx);
                            window.focus(&viewer.focus_handle, cx);
                        }),
                    )))
                    .child(
                        tool_button(
                            "viewer-edit",
                            Lucide::SlidersHorizontal,
                            "Edit Photo",
                            editing || self.can_edit(),
                            cx.listener(|viewer, _: &ClickEvent, window, cx| {
                                viewer.toggle_editing(window, cx);
                                window.focus(&viewer.focus_handle, cx);
                            }),
                        )
                        .selected(editing),
                    )
                    .child(div().pl_3().child(self.render_stepping(narrow, cx)))
                    .children(self.render_format(cx)),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(tool_button(
                        "viewer-zoom-out",
                        Lucide::ZoomOut,
                        "Zoom Out",
                        self.can_zoom_out(),
                        cx.listener(|viewer, _: &ClickEvent, window, cx| {
                            viewer.zoom_from_toolbar(|state| state.zoom_out(None), window, cx);
                        }),
                    ))
                    .child(
                        div()
                            .w(px(48.))
                            .text_center()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(zoom),
                    )
                    .child(tool_button(
                        "viewer-zoom-in",
                        Lucide::ZoomIn,
                        "Zoom In",
                        self.can_zoom_in(),
                        cx.listener(|viewer, _: &ClickEvent, window, cx| {
                            viewer.zoom_from_toolbar(|state| state.zoom_in(None), window, cx);
                        }),
                    ))
                    .child(
                        text_button(
                            "viewer-fit",
                            "Fit",
                            "Fit to Window",
                            self.is_fitted(),
                            cx.listener(|viewer, _: &ClickEvent, window, cx| {
                                viewer.zoom_from_toolbar(
                                    |state| state.set_zoom(Zoom::Fit, None),
                                    window,
                                    cx,
                                );
                            }),
                        )
                        .disabled(cropping),
                    )
                    .child(
                        text_button(
                            "viewer-actual-size",
                            "100%",
                            "100%",
                            self.is_actual_size(),
                            cx.listener(|viewer, _: &ClickEvent, window, cx| {
                                viewer.zoom_from_toolbar(
                                    |state| state.zoom_to(1.0, None),
                                    window,
                                    cx,
                                );
                            }),
                        )
                        .disabled(cropping),
                    )
                    .child(tool_button(
                        "viewer-full-screen",
                        Lucide::Maximize,
                        "Full Screen",
                        !editing,
                        cx.listener(|viewer, _: &ClickEvent, window, cx| {
                            window.toggle_fullscreen();
                            window.focus(&viewer.focus_handle, cx);
                            cx.notify();
                        }),
                    )),
            )
    }

    /// How the viewer steps, as three buttons in one: photo by photo, by shot with the photo
    /// alone, or side by side, the one on filled with the accent; with `narrow`, their icons
    /// alone. Each button has its click, which Enter and Space make too, as a group's own click
    /// handler doesn't hear them; one on the way that's on changes nothing, but gives the keyboard
    /// back to the photo. Waits while editing, which doesn't step, the way on faintly filled.
    fn render_stepping(&self, narrow: bool, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let on = self.state.stepping();
        let editing = self.editing.is_some();
        let buttons = STEPPINGS.map(|(stepping, id, icon, label, command)| {
            let checked = stepping == on;
            Button::new(id)
                .icon(icon)
                .when(!narrow, |button| button.label(label))
                .outline()
                .small()
                .selected(checked)
                .disabled(editing)
                .tooltip(commands::tooltip(command))
                .when(checked, |button| {
                    if editing {
                        button.bg(theme.primary.opacity(0.2))
                    } else {
                        button
                            .bg(theme.primary)
                            .border_color(theme.primary)
                            .text_color(theme.primary_foreground)
                    }
                })
                .on_click(cx.listener(move |viewer, _: &ClickEvent, window, cx| {
                    viewer.set_stepping_from_toolbar(stepping, window, cx);
                }))
        });
        ButtonGroup::new("viewer-stepping").children(buttons)
    }

    /// Stepping by shot alone, the format shown, named by its extension, with a menu of the
    /// shot's photos to show in its place, the one shown checked; where the shot has no photo in
    /// the format steps open, that it hasn't, as `no HIF`. Greyed out for a shot of one photo,
    /// and while editing. A test reads it as `ARW, no HIF`.
    fn render_format(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.state.stepping() != Stepping::Shot || self.state.position().is_none() {
            return None;
        }
        let open = self.state.path().to_path_buf();
        let shown = extension_of(&open);
        let formats: Vec<PathBuf> = self
            .state
            .formats()
            .into_iter()
            .map(Path::to_path_buf)
            .collect();
        // The shot has no photo in the format kept, not merely another one open, as after an
        // undo opens the photo that came back.
        let missing = self
            .state
            .kept_format()
            .filter(|kept| {
                !formats
                    .iter()
                    .any(|photo| ImageFormat::from_path(photo) == Some(kept.format))
            })
            .map(|kept| kept.extension.clone());
        let name = open
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let alone = formats.len() < 2;
        let said = match &missing {
            Some(missing) => format!("{shown}, no {missing}"),
            None => shown.clone(),
        };
        let viewer = cx.weak_entity();
        let menu = Button::new("viewer-format-menu")
            .label(if alone {
                shown.clone()
            } else {
                format!("{shown} ▾")
            })
            .outline()
            .small()
            .disabled(alone || self.editing.is_some())
            .tooltip(if alone {
                format!("{name} has no other format")
            } else {
                "Format shown (Up, Down)".to_owned()
            })
            .dropdown_menu(move |menu, _, _| {
                formats.iter().fold(menu, |menu, photo| {
                    let (viewer, picked) = (viewer.clone(), photo.clone());
                    menu.item(
                        PopupMenuItem::new(file_name(photo))
                            .checked(*photo == open)
                            .on_click(move |_, window, cx| {
                                let _ = viewer.update(cx, |viewer, cx| {
                                    viewer.format_from_menu(&picked, window, cx);
                                });
                            }),
                    )
                })
            });
        let missing = missing.map(|missing| {
            let tooltip = SharedString::from(format!(
                "{name} has no {missing}: the next shot with one shows its {missing}"
            ));
            div()
                .id("viewer-format-missing")
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .whitespace_nowrap()
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .child(format!("no {missing}"))
        });
        Some(
            h_flex()
                .id("viewer-format")
                .test_support()
                .aria_label(SharedString::from(said))
                .pl_2()
                .gap_2()
                .child(menu)
                .children(missing)
                .into_any_element(),
        )
    }

    /// The pane the photos are drawn in: on the theme's background, or on black in full screen.
    fn render_picture(&self, full_screen: bool, cx: &Context<Self>) -> impl IntoElement {
        // The pane is measured as it's drawn, so the pictures go where the zoom and the pane's
        // size put them in this very frame, even while the window is resized.
        let viewer = cx.entity();
        let dragged = viewer.clone();
        let picture = canvas(
            move |bounds, window, cx| {
                let scale = window.scale_factor();
                let (drawing, dropped) = viewer.update(cx, |viewer, cx| {
                    viewer.measure(bounds, scale, cx);
                    let pictures = viewer.drawing();
                    let mut dropped = viewer.swap_drawn(&pictures);
                    dropped.append(&mut viewer.retired);
                    // The looks' thumbnails let go of, as of a look deleted.
                    if let Some(editing) = &viewer.editing {
                        let retired = editing
                            .thumbnails
                            .update(cx, |thumbnails, _| thumbnails.take_retired());
                        dropped.extend(retired);
                    }
                    let crops = viewer.crop_overlays(bounds, scale, cx);
                    let dragging = viewer.crop_drag_cursor();
                    viewer.update_selection_pictures(cx);
                    viewer.update_veils(cx);
                    let retouch = viewer.retouch_overlays(bounds, cx);
                    let drawing = Drawing {
                        pictures,
                        crops,
                        hitboxes: Vec::new(),
                        dragging,
                        retouch,
                        accent: cx.theme().primary,
                    };
                    (drawing, dropped)
                });
                for image in dropped {
                    let _ = window.drop_image(image);
                }
                // The pointer takes the shape of what a press would take of the crop.
                let hitboxes = tools::crop_hitboxes(&drawing.crops, window);
                Drawing {
                    hitboxes,
                    ..drawing
                }
            },
            move |bounds, drawing, window, _| {
                let scale = window.scale_factor();
                let Drawing {
                    pictures: drawing,
                    crops,
                    hitboxes,
                    dragging,
                    retouch,
                    accent,
                } = drawing;
                for picture in drawing {
                    let at = placed(bounds, picture.bounds, scale);
                    // The whole picture is drawn, and the content mask of its cell, inside the
                    // pane's, hides what's outside. Asked to draw only the part inside, GPUI
                    // would cut that part out of the texture at whole photo pixels, so a
                    // zoomed-in picture would move in jumps: 16 screen pixels at 1600%.
                    let mask = ContentMask {
                        bounds: cell_in(bounds, picture.cell),
                    };
                    window.with_content_mask(Some(mask), |window| {
                        let _ =
                            window.paint_image(at, at, Corners::default(), picture.image, 0, false);
                    });
                }
                tools::paint_crop(&crops, window);
                tools::paint_retouch(retouch, accent, window);
                match dragging {
                    // Wherever the pointer goes while the crop is dragged.
                    Some(cursor) => window.set_window_cursor_style(cursor),
                    None => {
                        for (hitbox, cursor) in &hitboxes {
                            window.set_cursor_style(*cursor, hitbox);
                        }
                    }
                }
                // A drag goes on wherever the pointer goes, until the button is let go.
                let viewer = dragged.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        viewer.update(cx, |viewer, cx| viewer.drag_to(event, window, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    let button = matches!(event.button, MouseButton::Left | MouseButton::Middle);
                    if phase == DispatchPhase::Bubble && button {
                        dragged.update(cx, |viewer, cx| viewer.end_drag(window, cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        // While the crop is chosen, the crop's parts give the pointer its shape. A retouch tool
        // draws, but with Space held.
        let cursor = if self.is_cropping() {
            CursorStyle::Arrow
        } else if self.drag.is_some() {
            CursorStyle::ClosedHand
        } else if self.retouch_tool().is_some() {
            if self.space {
                CursorStyle::OpenHand
            } else {
                CursorStyle::Crosshair
            }
        } else if self.state.can_pan() {
            CursorStyle::OpenHand
        } else {
            CursorStyle::Arrow
        };
        let menu_viewer = cx.entity();
        let availability = self.availability.clone();
        div()
            .id("viewer-picture")
            .test_support()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .when(full_screen, |pane| pane.bg(black()))
            .cursor(cursor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|viewer, event: &MouseDownEvent, window, cx| {
                    viewer.mouse_down(event, window, cx);
                }),
            )
            // The middle button drags the picture, as while a retouch tool draws with the left.
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|viewer, event: &MouseDownEvent, _, cx| {
                    if !viewer.is_cropping() {
                        viewer.pan_pressed(event, cx);
                    }
                }),
            )
            // Before the menu opens: its file commands are for the photo under the pointer.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|viewer, event: &MouseDownEvent, _, _| {
                    viewer.menu_photo = viewer.photo_at(event.position);
                }),
            )
            .on_scroll(cx.listener(|viewer, event: &ScrollEvent, _, cx| viewer.scroll(event, cx)))
            .on_pinch(cx.listener(|viewer, event: &PinchEvent, _, cx| viewer.pinch(event, cx)))
            .child(picture)
            .children(self.render_overlays(cx))
            .children(self.render_shot_name())
            .children(self.render_previewing(cx))
            .children(self.render_pins(cx))
            .children(self.render_action_bar(cx))
            .context_menu(move |menu, _, cx| {
                // Read before the viewer is updated: the browser reads the viewer for it.
                let availability = availability
                    .as_ref()
                    .map(|availability| availability(cx))
                    .unwrap_or_default();
                menu_viewer.update(cx, |viewer, cx| viewer.context_menu(menu, availability, cx))
            })
    }

    /// What the pane shows over the pictures. A photo alone has nothing there, unless it can't be
    /// shown; side by side, each cell has the photo's name in its corner with a button to delete
    /// it, and anything it says in place of the photo.
    fn render_overlays(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        if self.state.position().is_none() {
            let gone = notice(
                None,
                "This photo is no longer in the folder.",
                None,
                None,
                cx,
            );
            return vec![whole_pane(gone)];
        }
        // The last photos' names stay with their pictures.
        if let Some(stale) = &self.stale {
            return stale
                .names
                .iter()
                .enumerate()
                .map(|(at, (cell, name))| cell_overlay(at, *cell, name.clone(), None, None))
                .collect();
        }
        let names = self.names();
        if names.is_empty() {
            return self
                .shown
                .iter()
                .filter_map(|photo| self.render_notice(photo, cx))
                .map(whole_pane)
                .collect();
        }
        self.shown
            .iter()
            .zip(names)
            .enumerate()
            .map(|(at, (photo, (cell, name)))| {
                let delete = self.render_cell_delete(at, photo, &name, cx);
                cell_overlay(at, cell, name, Some(delete), self.render_notice(photo, cx))
            })
            .collect()
    }

    /// The name the pane shows in its corner, stepping by shot alone: the photo open's, as the
    /// formats of a shot look alike. None while editing, as the panel's header names it, and it
    /// would be over what's retouched.
    fn shot_tag(&self) -> Option<SharedString> {
        let shows = self.state.stepping() == Stepping::Shot
            && self.editing.is_none()
            && self.state.position().is_some();
        shows.then(|| file_name(self.state.path()).into())
    }

    /// The photo's name in the pane's top left, stepping by shot alone, full screen too, where
    /// it's all that says which format shows. Through a step, the last photo's stays with its
    /// picture until the next one's shows. A test reads it as its label.
    fn render_shot_name(&self) -> Option<AnyElement> {
        let now = self.shot_tag()?;
        // What's on screen is the last photos' picture: its photo's name, whichever way the
        // viewer stepped then, and none over cells side by side, which have theirs.
        let name = match &self.stale {
            Some(stale) => match stale.pictures.as_slice() {
                [alone] if stale.names.is_empty() => SharedString::from(file_name(&alone.photo)),
                _ => return None,
            },
            None => now,
        };
        let tag = name_chip(name.clone())
            .id("viewer-shot-name")
            .test_support()
            .aria_label(name);
        Some(
            div()
                .absolute()
                .top_2()
                .left_2()
                .child(tag)
                .into_any_element(),
        )
    }

    /// While the pointer rests on a look's tile in the strip, what the photo shows meanwhile, at
    /// its top: `Previewing Mono · click to apply`.
    fn render_previewing(&self, cx: &App) -> Option<AnyElement> {
        let editing = self
            .editing
            .as_ref()
            .filter(|editing| !editing.seen.cropping)?;
        // The original shows in the preview's place too.
        if editing.panel.read(cx).state().shows_original() {
            return None;
        }
        let name = editing.previewing.clone()?;
        let text = SharedString::from(format!("Previewing {name} · click to apply"));
        let tag = div()
            .id("viewer-previewing")
            .test_support()
            .aria_label(text.clone())
            .px_2()
            .py_0p5()
            .rounded_sm()
            .bg(black().opacity(0.72))
            .text_color(white())
            .text_xs()
            .whitespace_nowrap()
            .child(text);
        Some(
            h_flex()
                .absolute()
                .top_2()
                .left_0()
                .right_0()
                .justify_center()
                .child(tag)
                .into_any_element(),
        )
    }

    /// The button by a cell's name that asks to delete the photo in it alone.
    fn render_cell_delete(
        &self,
        at: usize,
        photo: &Photo,
        name: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let path = photo.path.clone();
        let chip = ButtonCustomVariant::new(cx)
            .color(black().opacity(0.6))
            .foreground(white())
            .hover(black().opacity(0.8))
            .active(black().opacity(0.9));
        div()
            // The press stops here: on the pane it would start a drag, or twice, zoom.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Button::new(("viewer-cell-delete", at))
                    .icon(Lucide::Trash)
                    .custom(chip)
                    .xsmall()
                    .tooltip(format!("Delete {name}…"))
                    .on_click(cx.listener(move |viewer, _: &ClickEvent, window, cx| {
                        cx.emit(ViewerEvent::Delete(vec![path.clone()]));
                        window.focus(&viewer.focus_handle, cx);
                    })),
            )
            .into_any_element()
    }

    /// What a photo's cell says in place of the photo, when it can't show it.
    fn render_notice(&self, photo: &Photo, cx: &App) -> Option<AnyElement> {
        if let Some(error) = &photo.error {
            return Some(notice(
                Some(IconName::TriangleAlert),
                "Can't show this photo",
                Some(error.to_string()),
                None,
                cx,
            ));
        }
        (self.show_loading && !photo.has_picture())
            .then(|| notice(None, "Loading…", None, None, cx))
    }

    fn render_status_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        // Side by side, the names of the photos shown.
        let shot = self.state.shot();
        let name = if shot.is_empty() {
            file_name(self.state.path())
        } else {
            let names: Vec<String> = shot.into_iter().map(file_name).collect();
            names.join(", ")
        };
        // Stepping by shot, the place counts shots, and says so.
        let by_shot = self.state.steps_by_shot();
        let place = self
            .state
            .position()
            .map(|(at, of)| match (by_shot, of) {
                (false, _) => format!("{at} / {of}"),
                (true, 1) => format!("{at} / {of} shot"),
                (true, _) => format!("{at} / {of} shots"),
            })
            .unwrap_or_default();
        // While editing, the size of the frame the edit makes, which a crop dragged changes, of
        // the photo turned, the original shown in it too.
        let geometry = self
            .editing
            .as_ref()
            .map(|editing| editing.panel.read(cx).state().geometry())
            .unwrap_or_default();
        let dimensions = self
            .state
            .whole_dimensions()
            .map(|whole| {
                let (width, height) = geometry.frame(whole);
                if geometry.crop.is_whole() {
                    format!("{width} × {height}")
                } else {
                    let (all_width, all_height) = geometry.turn.size(whole);
                    format!("{width} × {height} of {all_width} × {all_height}")
                }
            })
            .unwrap_or_default();
        let zoom = self.state.scale().map(zoom_label).unwrap_or_default();
        // The browser's job under way shows in place of the names, as in the browser.
        let start = match &self.job {
            Some(job) => job_status(
                job,
                cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(ViewerEvent::CancelJob)),
            )
            .into_any_element(),
            None => status_text("viewer-name", name)
                .min_w_0()
                .truncate()
                .into_any_element(),
        };
        let theme = cx.theme();
        h_flex()
            .flex_none()
            .justify_between()
            .gap_4()
            .h(px(26.))
            .px_3()
            .border_t_1()
            .border_color(theme.status_bar_border)
            .bg(theme.status_bar)
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(start)
            .child(
                h_flex()
                    .flex_none()
                    .gap_4()
                    .child(status_text("viewer-dimensions", dimensions))
                    .child(status_text("viewer-zoom", zoom))
                    .child(status_text("viewer-place", place)),
            )
    }
}

impl Focusable for Viewer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Full screen, the photo is alone: no toolbar or status bar, and the browser hides the
        // menu bar.
        let full_screen = window.is_fullscreen();
        let narrow = window.viewport_size().width < px(NARROW_TOOLBAR);
        let (panel, strip) = self
            .editing
            .as_ref()
            .map(|editing| (editing.panel.clone(), editing.strip.clone()))
            .unzip();
        let cropping = self.is_cropping();
        let retouching = self.retouch_tool();
        // While editing, edit mode's keys take over from the viewer's where both have one, and
        // while a tool is open, the tool's from edit mode's.
        let context = if cropping {
            VIEWER_CROPPING_CONTEXT
        } else if retouching.is_some() {
            VIEWER_RETOUCHING_CONTEXT
        } else if panel.is_some() {
            VIEWER_EDITING_CONTEXT
        } else {
            VIEWER_CONTEXT
        };
        // The rail of tools, on the photo's left while editing.
        let rail = panel.is_some().then(|| {
            let open = if cropping {
                Some(Tool::Crop)
            } else {
                retouching
            };
            tools::rail(
                open,
                cx.listener(|viewer, tool: &Tool, window, cx| {
                    viewer.tool_command(*tool, window, cx);
                }),
                cx,
            )
        });
        // The looks wait, dimmed, while the crop is chosen.
        let strip = strip.map(|strip| {
            div()
                .relative()
                .w_full()
                .child(strip)
                .when(cropping, |strip| {
                    strip.opacity(0.4).child(
                        div()
                            .id("looks-waits")
                            .test_support()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .occlude(),
                    )
                })
        });
        v_flex()
            .id("viewer")
            .key_context(context)
            .track_focus(&self.focus_handle)
            // Esc leaves full screen too: the browser does that as the viewer closes. While
            // editing, the edit is left first.
            .on_action(cx.listener(|viewer, _: &ClosePhoto, window, cx| {
                viewer.done_editing(Then::Close, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &ToggleFullScreen, window, cx| {
                if viewer.editing.is_none() {
                    window.toggle_fullscreen();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|viewer, _: &ToggleSideBySide, _, cx| {
                viewer.toggle_side_by_side(cx);
            }))
            .on_action(cx.listener(|viewer, _: &ToggleStepByShot, _, cx| {
                viewer.toggle_step_by_shot(cx);
            }))
            .on_action(cx.listener(|viewer, _: &StepByPhoto, _, cx| {
                viewer.set_stepping(Stepping::Photo, cx);
            }))
            .on_action(cx.listener(|viewer, _: &PreviousFormat, _, cx| {
                viewer.switch_format(false, cx);
            }))
            .on_action(cx.listener(|viewer, _: &NextFormat, _, cx| {
                viewer.switch_format(true, cx);
            }))
            .on_action(cx.listener(|viewer, _: &EditPhoto, window, cx| {
                viewer.edit_command(false, None, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &EditWholeShot, window, cx| {
                viewer.edit_command(true, None, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &DoneEditing, window, cx| {
                viewer.done_editing(Then::StopEditing, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &ShowOriginal, window, cx| {
                viewer.with_panel(|panel, _, cx| panel.toggle_original(cx), window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &ShowLooks, _, cx| viewer.toggle_looks(cx)))
            .on_action(cx.listener(|viewer, _: &ResetEdit, window, cx| {
                viewer.with_panel(|panel, window, cx| panel.reset(window, cx), window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &SaveAsJpeg, window, cx| {
                viewer.save_edit(Then::KeepEditing, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &SaveAsLook, window, cx| {
                viewer.with_panel(
                    |panel, window, cx| panel.save_as_look(window, cx),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|viewer, _: &CropPhoto, window, cx| {
                viewer.crop_command(None, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &UseLasso, window, cx| {
                viewer.retouch_command(Tool::Lasso, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &UseBrush, window, cx| {
                viewer.retouch_command(Tool::Brush, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &UseWand, window, cx| {
                viewer.retouch_command(Tool::Wand, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &UseHeal, window, cx| {
                viewer.retouch_command(Tool::Heal, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &SmallerBrush, window, cx| {
                viewer.with_panel(
                    |panel, window, cx| panel.resize_brush(false, window, cx),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|viewer, _: &LargerBrush, window, cx| {
                viewer.with_panel(
                    |panel, window, cx| panel.resize_brush(true, window, cx),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|viewer, _: &RemoveSelection, window, cx| {
                let remove = new_remove(viewer.retouch_tool(), cx);
                viewer.retouch_selection(remove, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &BlurSelection, window, cx| {
                let kind = Kind::Blur { amount: BLUR_START };
                viewer.retouch_selection(kind, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &PixelateSelection, window, cx| {
                let kind = Kind::Pixelate {
                    size: PIXELATE_START,
                };
                viewer.retouch_selection(kind, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &AdjustSelection, window, cx| {
                viewer.retouch_selection(Kind::Adjust(Box::default()), window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &DropSelection, window, cx| {
                viewer.drop_selection(window, cx);
            }))
            // Space held, a retouch tool's drag pans. Nothing binds it, so it comes here.
            .on_key_down(cx.listener(|viewer, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "space" && !viewer.space {
                    viewer.space = true;
                    cx.notify();
                }
            }))
            .on_key_up(cx.listener(|viewer, event: &KeyUpEvent, _, cx| {
                if event.keystroke.key == "space" && viewer.space {
                    viewer.space = false;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|viewer, _: &ApplyCrop, window, cx| {
                viewer.finish_crop(true, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &CancelCrop, window, cx| {
                viewer.finish_crop(false, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &SwapCropOrientation, window, cx| {
                viewer.with_panel(|panel, _, cx| panel.swap_orientation(cx), window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &FullPhoto, window, cx| {
                viewer.with_panel(|panel, window, cx| panel.uncrop(window, cx), window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &ResetCrop, window, cx| {
                viewer.with_panel(
                    |panel, window, cx| panel.reset_geometry(window, cx),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|viewer, _: &RotateLeft, window, cx| {
                viewer.with_panel(
                    |panel, window, cx| panel.rotate(false, window, cx),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|viewer, _: &RotateRight, window, cx| {
                viewer.with_panel(
                    |panel, window, cx| panel.rotate(true, window, cx),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|viewer, _: &FlipHorizontal, window, cx| {
                viewer.with_panel(|panel, window, cx| panel.flip(true, window, cx), window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &FlipVertical, window, cx| {
                viewer.with_panel(
                    |panel, window, cx| panel.flip(false, window, cx),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|viewer, _: &DeletePhoto, window, cx| {
                viewer.delete_shown(window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &CopyFiles, window, cx| {
                viewer.act(FileAction::Copy, None, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &CopyAsJpeg, window, cx| {
                viewer.act(FileAction::CopyAsJpeg, None, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &CopyPath, window, cx| {
                viewer.act(FileAction::CopyPath, None, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &Rename, window, cx| {
                viewer.act(FileAction::Rename, None, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &MoveTo, window, cx| {
                viewer.act(FileAction::MoveTo, None, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &CopyTo, window, cx| {
                viewer.act(FileAction::CopyTo, None, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &ShowInExplorer, window, cx| {
                viewer.act(FileAction::ShowInExplorer, None, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &ShowProperties, window, cx| {
                viewer.act(FileAction::ShowProperties, None, window, cx);
            }))
            .on_action(cx.listener(|viewer, _: &ShowPhotoDetails, window, cx| {
                viewer.act(FileAction::ShowPhotoDetails, None, window, cx);
            }))
            // Whatever the last change was, as in the folder: the browser keeps the history.
            // While editing, the edit's own.
            .on_action(cx.listener(|viewer, _: &Undo, window, cx| viewer.undo(window, cx)))
            .on_action(cx.listener(|viewer, _: &Redo, window, cx| viewer.redo(window, cx)))
            // The mouse's back and forward buttons step, as they go back and forward in a browser.
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|viewer, _: &MouseDownEvent, _, cx| viewer.go(Step::Previous, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|viewer, _: &MouseDownEvent, _, cx| viewer.go(Step::Next, cx)),
            )
            .on_action(cx.listener(|viewer, _: &PreviousPhoto, _, cx| {
                viewer.step_by_key(Step::Previous, cx);
            }))
            .on_action(cx.listener(|viewer, _: &NextPhoto, _, cx| {
                viewer.step_by_key(Step::Next, cx);
            }))
            .on_action(cx.listener(|viewer, _: &FirstPhoto, _, cx| {
                viewer.step_by_key(Step::First, cx);
            }))
            .on_action(cx.listener(|viewer, _: &LastPhoto, _, cx| {
                viewer.step_by_key(Step::Last, cx);
            }))
            // The keys zoom around the middle of the pane.
            .on_action(cx.listener(|viewer, _: &ZoomIn, _, cx| {
                viewer.zoom(|state| state.zoom_in(None), cx);
            }))
            .on_action(cx.listener(|viewer, _: &ZoomOut, _, cx| {
                viewer.zoom(|state| state.zoom_out(None), cx);
            }))
            .on_action(cx.listener(|viewer, _: &FitToWindow, _, cx| {
                viewer.zoom(|state| state.set_zoom(Zoom::Fit, None), cx);
            }))
            .on_action(cx.listener(|viewer, _: &ActualSize, _, cx| {
                viewer.zoom(|state| state.zoom_to(1.0, None), cx);
            }))
            .size_full()
            .when(!full_screen, |viewer| {
                viewer.child(self.render_toolbar(narrow, cx))
            })
            // The edit panel, while editing, beside the photo, and the looks strip under it.
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .children(rail)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(self.render_picture(full_screen, cx))
                            .children(strip),
                    )
                    .children(panel),
            )
            .when(!full_screen, |viewer| {
                viewer.child(self.render_status_bar(cx))
            })
    }
}

/// The color a selection is filled with on screen, BGRA: `accent` at [`SELECTION_OPACITY`].
fn selection_color(accent: Hsla) -> [u8; 4] {
    let rgb = accent.to_rgb();
    let level = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        level(rgb.b),
        level(rgb.g),
        level(rgb.r),
        level(SELECTION_OPACITY),
    ]
}

/// A picture of `area` over a photo `whole`, upright, filled with `color`, BGRA with its alpha,
/// at most [`SELECTION_SIDE`] long, turned as `turn` turns the photo: within the rectangle it
/// lies in, with that rectangle of the upright photo, as parts of its width and height.
fn selection_picture(
    area: &Area,
    whole: (u32, u32),
    turn: Turn,
    color: [u8; 4],
) -> Option<(Arc<RenderImage>, [f32; 4])> {
    let size = fitted(whole, SELECTION_SIDE);
    let coverage = area.mask(size.0, size.1)?;
    let painted = coverage.painted(color);
    turned_picture(&painted, coverage.bounds, size, turn)
}

/// A picture of the area `shapes` make over a photo `whole`, upright, unfeathered, as the area of
/// the layer the pointer is on is tinted: white at [`TINT_FILL`] inside and outlined along its
/// edge, BGRA, at most [`SELECTION_SIDE`] long, turned as `turn` turns the photo, with the
/// rectangle of the upright photo it lies in, as parts of its width and height.
fn tint_picture(
    shapes: &[(Op, Shape)],
    whole: (u32, u32),
    turn: Turn,
) -> Option<(Arc<RenderImage>, [f32; 4])> {
    let area = Area {
        shapes: shapes.to_vec(),
        feather: 0.0,
    };
    let size = fitted(whole, SELECTION_SIDE);
    let coverage = area.mask(size.0, size.1)?;
    let painted = coverage.outlined(TINT_FILL, TINT_LINE, TINT_SHADE);
    turned_picture(&painted, coverage.bounds, size, turn)
}

/// A picture of what the wand picked of the area `shapes` make over a photo `whole`, upright, in
/// [`VEIL_COLOR`], as [`selection_picture`] makes one; none where it picked nothing.
fn wand_picked_picture(
    shapes: &[(Op, Shape)],
    whole: (u32, u32),
    turn: Turn,
) -> Option<(Arc<RenderImage>, [f32; 4])> {
    let picked: Vec<(Op, Shape)> = shapes
        .iter()
        .filter(|(op, _)| *op == Op::Add)
        .flat_map(|(_, shape)| shape.leaves())
        .filter(|shape| matches!(shape, Shape::Bitmap { .. }))
        .map(|shape| (Op::Add, shape.clone()))
        .collect();
    if picked.is_empty() {
        return None;
    }
    let area = Area {
        shapes: picked,
        feather: 0.0,
    };
    selection_picture(&area, whole, turn, VEIL_COLOR)
}

/// A picture of `painted`, BGRA pixels of the rectangle `bounds` of a picture of the whole photo,
/// upright, `size`, turned as `turn` turns the photo, with that rectangle of the upright photo, as
/// parts of its width and height.
fn turned_picture(
    painted: &[u8],
    bounds: retouch::Rect,
    size: (u32, u32),
    turn: Turn,
) -> Option<(Arc<RenderImage>, [f32; 4])> {
    let turned = Geometry {
        turn,
        ..Geometry::default()
    };
    let mapping = turned.mapping((bounds.width, bounds.height));
    let (width, height) = mapping.size();
    let pixels = gather(painted, 4, &mapping);
    let image = ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(width, height, pixels)?;
    let (across, down) = (size.0 as f32, size.1 as f32);
    let upright = [
        bounds.left as f32 / across,
        bounds.top as f32 / down,
        bounds.right() as f32 / across,
        bounds.bottom() as f32 / down,
    ];
    Some((Arc::new(RenderImage::new([Frame::new(image)])), upright))
}

/// How far a brush `radius` across, a part of the long side of a photo `whole`, upright, reaches
/// on screen, in logical pixels, with the photo's frame, as `geometry` makes it, drawn at
/// `drawn`.
fn brush_on_screen(radius: f32, whole: (u32, u32), drawn: Drawn, geometry: &Geometry) -> f64 {
    let frame = geometry.frame(whole);
    let per_pixel = drawn.width / f64::from(frame.0.max(1));
    f64::from(radius) * f64::from(whole.0.max(whole.1)) * per_pixel
}

/// Where the pins of `retouches`, a layer's, go over a photo `whole`, upright, whose frame, as
/// `geometry` makes it, is drawn at `drawn`: each at the middle of the part of its area in the
/// frame, with its number in the layer, from 1, the first made, moved along to the right while it
/// would be over one before it. A retouch whose area is outside the frame, or whose pin would be
/// outside `clip`, has none.
fn pin_places<'a>(
    retouches: &'a [Retouch],
    whole: (u32, u32),
    drawn: Drawn,
    geometry: &Geometry,
    clip: Bounds<Pixels>,
) -> Vec<(usize, &'a Retouch, Point<Pixels>)> {
    // The frame in the upright photo, as parts of its width and height.
    let corners = [
        (drawn.left, drawn.top),
        (drawn.left + drawn.width, drawn.top + drawn.height),
    ]
    .map(|at| selection::upright_at(drawn, geometry, at));
    let least = [
        corners[0][0].min(corners[1][0]),
        corners[0][1].min(corners[1][1]),
    ];
    let most = [
        corners[0][0].max(corners[1][0]),
        corners[0][1].max(corners[1][1]),
    ];
    let side = px(PIN_SIDE);
    let mut places: Vec<(usize, &Retouch, Point<Pixels>)> = Vec::new();
    for (at, retouch) in retouches.iter().enumerate() {
        let Some([left, top, right, bottom]) = retouch.area.extent(whole) else {
            continue;
        };
        let (left, top) = (left.max(least[0]), top.max(least[1]));
        let (right, bottom) = (right.min(most[0]), bottom.min(most[1]));
        if left >= right || top >= bottom {
            continue;
        }
        let middle = [(left + right) / 2., (top + bottom) / 2.];
        let mut place = window_point(selection::drawn_at(drawn, geometry, middle));
        while places.iter().any(|(_, _, other)| {
            (other.x - place.x).abs() < side && (other.y - place.y).abs() < side
        }) {
            place.x += side + px(PIN_GAP);
        }
        if clip.contains(&place) {
            places.push((at + 1, retouch, place));
        }
    }
    places
}

/// `bounds` in the window as the selection's points are drawn by.
fn drawn(bounds: Bounds<Pixels>) -> Drawn {
    Drawn {
        left: f64::from(bounds.left().as_f32()),
        top: f64::from(bounds.top().as_f32()),
        width: f64::from(bounds.size.width.as_f32()),
        height: f64::from(bounds.size.height.as_f32()),
    }
}

/// The point `(x, y)` of the window.
fn window_point((x, y): (f64, f64)) -> Point<Pixels> {
    point(px(x as f32), px(y as f32))
}

/// The size with `whole`'s shape whose longer side is `side`, or `whole` if it's smaller.
fn fitted(whole: (u32, u32), side: u32) -> (u32, u32) {
    let long = whole.0.max(whole.1).max(1);
    if long <= side {
        return (whole.0.max(1), whole.1.max(1));
    }
    let scale = f64::from(side) / f64::from(long);
    let length = |pixels: u32| ((f64::from(pixels) * scale).round() as u32).clamp(1, side);
    (length(whole.0), length(whole.1))
}

/// Whether a part of `area` covers more of a photo `whole` than a Remove fills well,
/// [`LARGE_REMOVE`], as a small picture of it says: its parts there are its pieces that don't
/// touch, as a Remove fills those far apart each on its own ([`retouch::fill::parts`]).
fn covers_much(area: &Area, whole: (u32, u32)) -> bool {
    let size = fitted(whole, 256);
    let Some(coverage) = area.mask(size.0, size.1) else {
        return false;
    };
    let bounds = coverage.bounds;
    let hole = retouch::fill::Mask {
        bounds,
        inside: coverage.alpha.iter().map(|&alpha| alpha > 0.0).collect(),
    };
    // How much of the photo each part covers, as the coverage has it.
    let covered = |part: &retouch::fill::Mask| -> f64 {
        let width = part.bounds.width as usize;
        (part.inside.iter().enumerate())
            .filter(|(_, inside)| **inside)
            .map(|(at, _)| {
                let x = (part.bounds.left - bounds.left) as usize + at % width;
                let y = (part.bounds.top - bounds.top) as usize + at / width;
                f64::from(coverage.alpha[y * bounds.width as usize + x])
            })
            .sum()
    };
    let whole_size = f64::from(size.0) * f64::from(size.1);
    retouch::fill::parts(&hole, |bounds| bounds)
        .iter()
        .any(|part| covered(part) / whole_size.max(1.0) > LARGE_REMOVE)
}

/// Says that much of the photo was taken out at once: its fill takes a while and comes out
/// better in parts.
fn tell_large_remove(window: &mut Window, cx: &mut App) {
    let note = Notification::new()
        .id::<LargeRemove>()
        .with_type(NotificationType::Info)
        .title("Removing a large area")
        .content(|_, _, _| {
            div()
                .id("large-remove")
                .test_support()
                .aria_label("Its fill takes a while: removing it in parts comes out better")
                .text_sm()
                .child("Its fill takes a while: removing it in parts comes out better.")
                .into_any_element()
        });
    window.push_notification(note, cx);
}

/// Names the notification that says much of the photo was removed at once.
struct LargeRemove;

/// The picture of the photo at `path` the wand picks from: the whole photo, upright, at most
/// [`retouch::WAND_MOST`] long, with `retouches` made of it, a Remove's patch as `patches` keep it
/// for `file`, the photo's file, or until it lands, the one `landed` names. Decodes the photo, so
/// call it off the UI thread.
fn wand_picture(
    path: &Path,
    retouches: &[Retouch],
    patches: &Patches,
    file: Option<&PhotoKey>,
    landed: &HashMap<u64, u64>,
) -> anyhow::Result<image::RgbaImage> {
    let made = imangoe_core::thumbnail::thumbnail(path, retouch::WAND_MOST)?;
    let mut picture = made.image;
    if let Some(file) = file.filter(|_| !retouches.is_empty()) {
        let size = picture.dimensions();
        let full = (made.full_width, made.full_height);
        retouch::apply_scaled(
            &mut picture,
            size,
            ChannelOrder::Rgba,
            full,
            retouches,
            patches,
            file,
            landed,
        );
    }
    Ok(picture)
}

/// Starts filling what `request` asks for, the Remove numbered `retouch`, `made` as
/// [`retouch::chain`] says it makes the photo, in the background, with the fill `engines` gives
/// for it, its patches kept in `patches`: the viewer is told as each lands, and how it ended.
fn start_fill(
    request: fills::Request,
    retouch: u64,
    made: u64,
    patches: Arc<Patches>,
    engines: Arc<Engines>,
    cx: &mut Context<Viewer>,
) -> Fill {
    let cancel = Arc::new(AtomicBool::new(false));
    let photo = request.path.clone();
    let (landed, landings) = async_channel::unbounded();
    let work = {
        let cancel = cancel.clone();
        cx.background_spawn(async move {
            fills::fill(&request, &patches, &engines, &cancel, &mut |whole| {
                let _ = landed.try_send(whole);
            })
        })
    };
    let task = cx.spawn({
        let photo = photo.clone();
        async move |viewer, cx| {
            // The work's end closes the channel.
            while let Ok(whole) = landings.recv().await {
                let landed = viewer.update(cx, |viewer, cx| {
                    viewer.fill_landed(&photo, retouch, made, whole, cx);
                });
                if landed.is_err() {
                    return;
                }
            }
            let outcome = work.await;
            let _ = viewer.update(cx, |viewer, cx| {
                viewer.fill_ended(&photo, retouch, made, outcome, cx);
            });
        }
    });
    Fill::new(photo, retouch, made, cancel, task)
}

/// A toolbar button for a command, with its label and key in a tooltip.
fn tool_button(
    id: &'static str,
    icon: impl Into<Icon>,
    command: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .icon(icon)
        .ghost()
        .small()
        .tooltip(commands::tooltip(command))
        .disabled(!enabled)
        .on_click(on_click)
}

/// A toolbar button with a word on it, for a command; `selected` while what it does is so.
fn text_button(
    id: &'static str,
    label: &'static str,
    command: &'static str,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .label(label)
        .ghost()
        .small()
        .selected(selected)
        .tooltip(commands::tooltip(command))
        .on_click(on_click)
}

/// Text in the status bar, which a test can read as its label.
fn status_text(id: &'static str, text: String) -> impl IntoElement + Styled {
    let text = SharedString::from(text);
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .child(text)
}

/// Something shown over the whole pane.
fn whole_pane(element: AnyElement) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(element)
        .into_any_element()
}

/// A cell of photos side by side, over the picture: the photo's file name in the corner, with the
/// button to delete it if it has one, and whatever the cell says in place of the photo. A test
/// reads the name as the cell's label.
fn cell_overlay(
    at: usize,
    cell: Cell,
    name: SharedString,
    delete: Option<AnyElement>,
    notice: Option<AnyElement>,
) -> AnyElement {
    div()
        .id(("viewer-cell", at))
        .test_support()
        .aria_label(name.clone())
        .absolute()
        .left(px(cell.left as f32))
        .top(px(cell.top as f32))
        .w(px(cell.width as f32))
        .h(px(cell.height as f32))
        .children(notice)
        .child(
            h_flex()
                .absolute()
                .top_2()
                .left_2()
                .gap_1()
                .child(name_chip(name))
                .children(delete),
        )
        .into_any_element()
}

/// A photo's file name over its picture, white on a dark chip, which shows on light and dark
/// photos alike.
fn name_chip(name: SharedString) -> Div {
    div()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .bg(black().opacity(0.6))
        .text_color(white())
        .text_xs()
        .whitespace_nowrap()
        .child(name)
}

/// Where in the window to draw a picture placed `at` in the pane `pane`, on a display with `scale`
/// screen pixels per logical one. Its corner goes on a whole screen pixel: GPUI rounds each edge to
/// one, so a corner half a pixel off would stretch a picture drawn at its own size by a pixel, and
/// blur it.
fn placed(pane: Bounds<Pixels>, at: ImageBounds, scale: f32) -> Bounds<Pixels> {
    let scale = f64::from(scale);
    let snap = |value: f64| px(((value * scale).round() / scale) as f32);
    Bounds::new(
        point(
            snap(f64::from(pane.origin.x.as_f32()) + at.left),
            snap(f64::from(pane.origin.y.as_f32()) + at.top),
        ),
        size(px(at.width as f32), px(at.height as f32)),
    )
}

/// Where the crop of `geometry` is over a photo drawn whole and turned at `photo`, in the window.
fn crop_over(photo: Bounds<Pixels>, geometry: &Geometry) -> Bounds<Pixels> {
    let crop = geometry.crop;
    let (width, height) = (photo.size.width, photo.size.height);
    Bounds::from_corners(
        point(
            photo.left() + width * crop.left as f32,
            photo.top() + height * crop.top as f32,
        ),
        point(
            photo.left() + width * crop.right as f32,
            photo.top() + height * crop.bottom as f32,
        ),
    )
}

/// Where `position`, a point of the window, is in the pixels of a frame `frame` in size drawn at
/// `photo`.
fn in_frame(photo: Bounds<Pixels>, frame: (u32, u32), position: Point<Pixels>) -> (f64, f64) {
    let part = |at: Pixels, start: Pixels, length: Pixels| {
        f64::from((at - start).as_f32()) / f64::from(length.as_f32()).max(1e-6)
    };
    (
        part(position.x, photo.left(), photo.size.width) * f64::from(frame.0),
        part(position.y, photo.top(), photo.size.height) * f64::from(frame.1),
    )
}

/// Where in the window a cell of the pane `pane` is.
fn cell_in(pane: Bounds<Pixels>, cell: Cell) -> Bounds<Pixels> {
    Bounds::new(
        point(
            pane.origin.x + px(cell.left as f32),
            pane.origin.y + px(cell.top as f32),
        ),
        size(px(cell.width as f32), px(cell.height as f32)),
    )
}

/// A photo's file name, as the status bar shows it.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The zoom as a percentage of the photo's own size, such as `26%`, with a decimal below 10%.
fn zoom_label(scale: f64) -> String {
    let percent = scale * 100.0;
    if percent < 9.95 {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_the_picture_on_whole_screen_pixels() {
        let pane = Bounds::new(point(px(0.), px(69.)), size(px(1280.), px(705.)));
        // A 1548 by 1032 copy centered in a pane 705 high is half a pixel off; it's drawn on a
        // whole pixel, at its own size.
        let at = ImageBounds {
            left: -134.0,
            top: -163.5,
            width: 1548.0,
            height: 1032.0,
        };
        let drawn = placed(pane, at, 1.0);
        assert_eq!(drawn.origin, point(px(-134.), px(-95.)));
        assert_eq!(drawn.size, size(px(1548.), px(1032.)));

        // At 150%, a whole screen pixel is two thirds of a logical one.
        let drawn = placed(pane, ImageBounds { left: 0.4, ..at }, 1.5);
        assert!((drawn.origin.x.as_f32() * 1.5 - 1.0).abs() < 1e-4);
        assert_eq!(drawn.size, size(px(1548.), px(1032.)));
    }

    #[test]
    fn a_remove_covers_much_by_its_largest_part() {
        let whole = (6000, 4000);
        let squares = |squares: &[[f32; 4]]| Area {
            shapes: (squares.iter())
                .flat_map(|&[left, top, right, bottom]| {
                    Area::lasso([[left, top], [right, top], [right, bottom], [left, bottom]]).shapes
                })
                .collect(),
            feather: 0.0,
        };
        // A fifth of the photo at once.
        assert!(covers_much(&squares(&[[0.1, 0.1, 0.5, 0.6]]), whole));
        // Five of about a twentieth each, 22% in all, far apart: each filled on its own.
        let apart: Vec<[f32; 4]> = (0..5)
            .map(|at| {
                let left = 0.02 + 0.2 * at as f32;
                [left, 0.1, left + 0.15, 0.4]
            })
            .collect();
        assert!(!covers_much(&squares(&apart), whole));
        assert!(!covers_much(&squares(&[[0.4, 0.4, 0.5, 0.5]]), whole));
    }

    #[test]
    fn says_the_zoom_as_a_percentage() {
        assert_eq!(zoom_label(1.0), "100%");
        assert_eq!(zoom_label(0.2616), "26%");
        assert_eq!(zoom_label(0.0612), "6.1%");
        assert_eq!(zoom_label(0.0999), "10%");
        assert_eq!(zoom_label(4.0), "400%");
    }
}
