//! The open photo and how it fits in the viewer. Input positions, drag distances and drawing
//! bounds are in logical pixels relative to the cell of the picture pane the photo is drawn in,
//! which for a photo shown alone is the whole pane. Zoom is in physical screen pixels per original
//! photo pixel, so 100% stays 1:1 at any Windows display scale.
//!
//! With Formats Side by Side on, the photo shows with the folder's other photos of the same name,
//! its shot, each in a cell of its own, and stepping goes from shot to shot. The cells show the
//! same part of the shot: the zoom and pan are the open photo's, and each other photo of the shot
//! is drawn in the rectangle that one takes.
//!
//! With Step by Shot on, the photo shows alone, and stepping goes from shot to shot as side by
//! side does. Either way, a step opens the shot's photo in the format kept, that of the photo
//! opened or stepped to photo by photo, or the shot's first photo when it has none in that format.
//! Stepping by shot alone, another format of the shot can take the photo's place
//! ([`ViewerState::open_format`]), drawn where it was.
//!
//! While it's edited, the photo may be turned, mirrored and cropped: the zoom fits, places and
//! pans its frame, the part shown, turned, as [`ViewerState::set_frame`] says, while the pictures
//! made of it are still of the whole photo, upright, as large as the frame needs them. The crop
//! tool keeps room around the frame for its handles.

use std::collections::HashMap;
use std::collections::hash_map::Entry as Slot;
use std::path::{Path, PathBuf};

use imangoe_core::browse::{Entry, shot_key};
use imangoe_core::format::ImageFormat;
use imangoe_core::geometry::Geometry;

/// Longest side the Windows renderer can upload in one texture.
const MAX_TEXTURE_SIDE: u32 = 16_384;

/// The closest the viewer zooms in: 1600%.
const MAX_ZOOM: f64 = 16.0;
/// The zoom levels Zoom In and Zoom Out step through, past Fit.
const ZOOM_STEPS: [f64; 17] = [
    1.0 / 16.0,
    1.0 / 12.0,
    1.0 / 8.0,
    1.0 / 6.0,
    1.0 / 4.0,
    1.0 / 3.0,
    1.0 / 2.0,
    2.0 / 3.0,
    1.0,
    1.5,
    2.0,
    3.0,
    4.0,
    6.0,
    8.0,
    12.0,
    16.0,
];
/// How much a notch of the mouse wheel zooms.
const WHEEL_NOTCH_ZOOM: f64 = 1.25;
/// The lines Windows scrolls for a notch of the wheel, unless the user changed it. The thumbnail
/// grid counts notches with it too.
pub(crate) const LINES_PER_NOTCH: f64 = 3.0;
/// The space between the cells of a shot's photos, in logical pixels.
const CELL_GAP: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zoom {
    Fit,
    /// An explicit magnification: 1.0 is 100%.
    Scale(f32),
}

#[derive(Debug, Clone, Copy)]
pub enum Step {
    First,
    Previous,
    Next,
    Last,
}

/// How the viewer steps, and what it shows of each step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stepping {
    /// Photo by photo, every photo alone.
    Photo,
    /// Shot by shot, the shot's photo in the format kept alone: Step by Shot.
    Shot,
    /// Shot by shot, the shot's photos side by side: Formats Side by Side.
    SideBySide,
}

/// The format a step to a shot opens: a photo's, with that photo's extension in capitals, as
/// `HIF`, which the toolbar names it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptFormat {
    pub format: ImageFormat,
    pub extension: String,
}

impl KeptFormat {
    /// The format of the photo at `path`, as its extension says.
    pub fn of(path: &Path) -> Option<Self> {
        Some(Self {
            format: ImageFormat::from_path(path)?,
            extension: extension_of(path),
        })
    }
}

/// A photo's extension in capitals, as `HIF`, which the toolbar names its format by.
pub fn extension_of(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_uppercase())
        .unwrap_or_default()
}

/// Where the photo open was drawn, zoomed in, as another format of its shot took its place: the
/// size of its frame, its scale, physical pixels to a photo pixel, and its pan. The other is
/// drawn there once its size is read.
#[derive(Debug, Clone, Copy)]
struct KeptView {
    frame: (u32, u32),
    scale: f64,
    pan: (f64, f64),
}

/// Where a run of format switches draws each format: the view the first of them kept, with the
/// zoom and pan the last one gave, which tell whether the user zoomed or panned since. Each
/// switch draws in that view's rectangle, not the last format's, which for formats of other
/// shapes would come out smaller at every round trip.
#[derive(Debug, Clone, Copy)]
struct Compared {
    view: KeptView,
    zoom: Zoom,
    pan: (f64, f64),
}

/// The whole picture's rectangle in its cell, before clipping to the cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageBounds {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// Where a photo of the shot is drawn in the pane, from its top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl Cell {
    /// How far a point is from the cell: 0 inside it.
    fn distance(&self, x: f64, y: f64) -> f64 {
        let across = (self.left - x).max(x - self.left - self.width).max(0.0);
        let down = (self.top - y).max(y - self.top - self.height).max(0.0);
        across.hypot(down)
    }
}

/// What to ask the decoder for, in pixels on the longer side of the upright photo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureSize {
    Fitted(u32),
    /// Original resolution, up to the renderer's texture limit.
    Full(u32),
}

impl PictureSize {
    /// Whether a picture already in memory will do. For fit, accept a preview up to 2% short
    /// (the camera's 1616-pixel preview for a 1620-pixel fit). For inspecting detail, be exact.
    pub fn covered_by(self, available_side: u32) -> bool {
        match self {
            Self::Fitted(side) => u64::from(available_side) * 100 >= u64::from(side) * 98,
            Self::Full(side) => available_side >= side,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Viewport {
    width: f64,
    height: f64,
    display_scale: f64,
    /// The room Fit keeps clear on each side, in logical pixels.
    margin: f64,
}

impl Viewport {
    fn fit(self, (width, height): (u32, u32)) -> f64 {
        let room = |length: f64| (length - 2.0 * self.margin).max(1.0);
        let logical_scale =
            (room(self.width) / f64::from(width)).min(room(self.height) / f64::from(height));
        (logical_scale * self.display_scale).min(1.0)
    }
}

#[derive(Debug)]
pub struct ViewerState {
    /// Only the photos, in the order supplied by the browser. Rebuilt on a listing change,
    /// not on every keystroke or frame.
    photos: Vec<PathBuf>,
    /// The `shot_key` of each photo, in the same order: which shot it's of.
    keys: Vec<String>,
    /// What the viewer steps through, in the order of their first photos: each photo's index in
    /// `photos`. Side by side or stepping by shot, these are the shots, the photos of one name;
    /// otherwise each photo is one on its own.
    shots: Vec<Vec<usize>>,
    side_by_side: bool,
    /// Step by Shot: with the photo shown alone, stepping goes from shot to shot.
    by_shot: bool,
    /// The format a step to a shot opens, when the shot has a photo in it: that of the photo
    /// opened, stepped to photo by photo, made the one open side by side, or switched to.
    format: Option<KeptFormat>,
    /// Where the photo open was drawn before another format of its shot took its place, zoomed
    /// in, until that one's size is read.
    kept_view: Option<KeptView>,
    /// Where the last format switched to was drawn, for the next switch to draw there too.
    compared: Option<Compared>,
    /// The photo open stays the one open, gone or not: another of its name doesn't take its
    /// place, as while it's edited alone.
    held: bool,
    /// The photo open: the one opened, or the one of the shot stepped to.
    path: PathBuf,
    /// The current shot's index, or its former place if it went away.
    index: usize,
    /// The original, upright sizes of the photos shown that have been read, independent of which
    /// preview is displayed. `None` for one whose size can't be read.
    sizes: HashMap<PathBuf, Option<(u32, u32)>>,
    /// The whole pane.
    pane: Option<Viewport>,
    /// The cell each photo shown gets in the pane, which the zoom fits it in.
    viewport: Option<Viewport>,
    zoom: Zoom,
    /// Displacement of the photo's center from the viewport's center, in original photo
    /// pixels. A resize or DPI change thus keeps the same photo pixel at the center.
    pan: (f64, f64),
    /// How the photos shown are turned, mirrored and cropped, as they're edited: the zoom fits
    /// their frames.
    geometry: Geometry,
    /// The room Fit keeps around the photos in their cells, in logical pixels, as for the crop's
    /// handles.
    margin: f64,
}

impl ViewerState {
    /// Opens the selected path only if it is a photo in this listing, with the other photos of its
    /// name if `side_by_side`. Steps to a shot open its photo in this one's format. The photos'
    /// sizes and the viewport can arrive in either order.
    pub fn open(entries: &[Entry], path: &Path, side_by_side: bool) -> Option<Self> {
        let photos = photo_paths(entries);
        let keys: Vec<String> = photos.iter().map(|photo| shot_key(photo)).collect();
        let mut state = Self {
            shots: shots(&keys, side_by_side),
            photos,
            keys,
            side_by_side,
            by_shot: false,
            format: KeptFormat::of(path),
            kept_view: None,
            compared: None,
            held: false,
            path: path.to_owned(),
            index: 0,
            sizes: HashMap::new(),
            pane: None,
            viewport: None,
            zoom: Zoom::Fit,
            pan: (0.0, 0.0),
            geometry: Geometry::default(),
            margin: 0.0,
        };
        state.index = state.shot_of(path)?;
        Some(state)
    }

    /// Shows the photos turned, mirrored and cropped as `geometry` says, with `margin` logical
    /// pixels kept clear around them at Fit. A frame of another shape or size starts at Fit.
    /// Says whether anything changed.
    pub fn set_frame(&mut self, geometry: Geometry, margin: f64) -> bool {
        let margin = if margin.is_finite() {
            margin.max(0.0)
        } else {
            0.0
        };
        if geometry == self.geometry && margin == self.margin {
            return false;
        }
        self.geometry = geometry;
        self.margin = margin;
        self.zoom = Zoom::Fit;
        self.pan = (0.0, 0.0);
        self.forget_views();
        self.relayout();
        true
    }

    /// Forgets where the formats switched to were drawn, as the photo's place in the pane is
    /// another now.
    fn forget_views(&mut self) {
        self.kept_view = None;
        self.compared = None;
    }

    /// The frame of a photo of the upright size `size`: as it shows, turned and cropped.
    fn frame_of(&self, size: (u32, u32)) -> (u32, u32) {
        self.geometry.frame(size)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_side_by_side(&self) -> bool {
        self.side_by_side
    }

    /// Whether Step by Shot is on: with the photo shown alone, stepping goes from shot to shot.
    pub fn is_by_shot(&self) -> bool {
        self.by_shot
    }

    /// Whether stepping goes from shot to shot: with Step by Shot, or side by side.
    pub fn steps_by_shot(&self) -> bool {
        self.side_by_side || self.by_shot
    }

    /// How the viewer steps: side by side, whichever way it steps alone; otherwise shot by shot
    /// with Step by Shot, or photo by photo.
    pub fn stepping(&self) -> Stepping {
        if self.side_by_side {
            Stepping::SideBySide
        } else if self.by_shot {
            Stepping::Shot
        } else {
            Stepping::Photo
        }
    }

    /// Steps as `stepping` says. Side by side keeps how the photo alone steps, which it goes back
    /// to once it's off. The photo stays open, at the same zoom with the same photo pixel in the
    /// middle of its cell, as far as the edges allow.
    pub fn set_stepping(&mut self, stepping: Stepping) {
        let (side_by_side, by_shot) = match stepping {
            Stepping::Photo => (false, false),
            Stepping::Shot => (false, true),
            Stepping::SideBySide => (true, self.by_shot),
        };
        if (side_by_side, by_shot) == (self.side_by_side, self.by_shot) {
            return;
        }
        self.side_by_side = side_by_side;
        self.by_shot = by_shot;
        self.regroup();
    }

    /// Shows the photo with the others of its name, or alone. It stays open, at the same zoom
    /// with the same photo pixel in the middle of its cell, as far as the edges allow.
    pub fn set_side_by_side(&mut self, on: bool) {
        if on == self.side_by_side {
            return;
        }
        self.side_by_side = on;
        self.regroup();
    }

    /// Steps from shot to shot with the photo shown alone, with `on`, or photo by photo. The
    /// photo stays open as it is.
    pub fn set_by_shot(&mut self, on: bool) {
        if on == self.by_shot {
            return;
        }
        self.by_shot = on;
        self.regroup();
    }

    /// The format a step to a shot opens, when the shot has a photo in it.
    pub fn kept_format(&self) -> Option<&KeptFormat> {
        self.format.as_ref()
    }

    /// Has steps to a shot open its photo in `format`, whatever the photo open's format, as
    /// the viewer did before it was opened again.
    pub fn keep_format(&mut self, format: KeptFormat) {
        self.format = Some(format);
    }

    /// Holds the photo open, with `held`, as while it's edited alone: should it go, no other
    /// photo of its name takes its place, as one otherwise does side by side or stepping by shot.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// Puts the photos in what's stepped through again, after either way of stepping changed,
    /// keeping the photo open, or if it went, its place among the others.
    fn regroup(&mut self) {
        // A photo gone was before the first photo of what Next would open, or past the end.
        let next = self
            .shots
            .get(self.index)
            .map_or(self.photos.len(), |shot| shot[0]);
        self.shots = shots(&self.keys, self.steps_by_shot());
        self.index = match self.shot_of(&self.path) {
            Some(index) => index,
            // After every shot whose first photo comes before that one.
            None => self.shots.iter().filter(|shot| shot[0] < next).count(),
        };
        // A format switched to and not yet read stays fitted.
        self.forget_views();
        self.forget_others();
        self.relayout();
    }

    /// The photos shown, one to a cell, in the browser's order: the photo open with the others of
    /// its name, or alone. None once it's no longer listed.
    pub fn shot(&self) -> Vec<&Path> {
        self.members()
            .unwrap_or_default()
            .iter()
            .map(|&photo| self.photos[photo].as_path())
            .collect()
    }

    /// What a command for the photos shown, such as Delete, takes, in the browser's order: side
    /// by side or stepping by shot, every photo of the open photo's name, whether it's shown or
    /// not; otherwise the photo open alone. None once it's no longer listed.
    pub fn whole_shot(&self) -> Vec<&Path> {
        if self.position().is_none() {
            return Vec::new();
        }
        self.shots[self.index]
            .iter()
            .map(|&photo| self.photos[photo].as_path())
            .collect()
    }

    /// The open photo's formats: the folder's photos of its name, itself included, in the
    /// browser's order, side by side or not. None once it's no longer listed. Stepping by shot,
    /// they're the shot open, which the toolbar reads at every frame; photo by photo, the folder
    /// is looked through for them.
    pub fn formats(&self) -> Vec<&Path> {
        if self.steps_by_shot() && self.position().is_some() {
            return self.whole_shot();
        }
        let Some(open) = self.photos.iter().position(|photo| *photo == self.path) else {
            return Vec::new();
        };
        let key = &self.keys[open];
        self.photos
            .iter()
            .zip(&self.keys)
            .filter(|(_, each)| *each == key)
            .map(|(photo, _)| photo.as_path())
            .collect()
    }

    /// Makes `path`, another of the photos shown, the one open, which the zoom follows. The same
    /// part of the shot stays in view: at Fit it stays fitted, and zoomed in, the photo stays
    /// drawn as large as it was, with the same point in the middle. Says whether it did.
    pub fn open_shown(&mut self, path: &Path) -> bool {
        if self.path == path || !self.is_shown(path) {
            return false;
        }
        // Worked out with the photo open before, which the new one is drawn in.
        let before = self.logical_scale();
        let scale = self
            .size_of(path)
            .and_then(|size| self.scale_for(self.frame_of(size)));
        self.path = path.to_owned();
        // Steps open its format from now on.
        self.format = KeptFormat::of(path);
        if let (Zoom::Scale(_), Some(scale)) = (self.zoom, scale) {
            self.zoom = Zoom::Scale(scale as f32);
        }
        // The pan is in the photo's own pixels, from the middle, which both photos share.
        if let (Some(before), Some(after)) = (before, self.logical_scale())
            && after > 0.0
        {
            self.pan = (self.pan.0 * before / after, self.pan.1 * before / after);
        }
        self.clamp_pan();
        true
    }

    /// Shows `path`, another photo of the shot open, in place of the photo open, stepping by shot
    /// alone, as the format menu does: it's the photo open, and steps open its format from now
    /// on. Zoomed in, it's drawn where the photo was, as large as it fits there, with the same
    /// point of the shot in the middle, once its size is read; until then, and at Fit, it's
    /// fitted. Switched to again before then, the next is drawn there too, and so is each of a
    /// run of switches while the zoom and pan stay as the last left them. Says whether it did.
    pub fn open_format(&mut self, path: &Path) -> bool {
        if self.stepping() != Stepping::Shot
            || self.path == path
            || self.position().is_none()
            || !self.formats().contains(&path)
        {
            return false;
        }
        let view = match (self.kept_view.take(), self.compared.take()) {
            (Some(waiting), _) => Some(waiting),
            (None, Some(compared)) if compared.zoom == self.zoom && compared.pan == self.pan => {
                Some(compared.view)
            }
            _ => self.view_now(),
        };
        self.path = path.to_owned();
        self.format = KeptFormat::of(path);
        self.zoom = Zoom::Fit;
        self.pan = (0.0, 0.0);
        self.forget_others();
        self.kept_view = view;
        self.relayout();
        true
    }

    /// Where the photo open is drawn, zoomed in, for another format to be drawn there.
    fn view_now(&self) -> Option<KeptView> {
        match self.zoom {
            Zoom::Fit => None,
            Zoom::Scale(_) => self
                .dimensions()
                .zip(self.scale())
                .map(|(frame, scale)| KeptView {
                    frame,
                    scale,
                    pan: self.pan,
                }),
        }
    }

    /// Whether the photo open, a format switched to zoomed in, waits for its size to be drawn
    /// where the photo before it was.
    pub fn keeps_view(&self) -> bool {
        self.kept_view.is_some()
    }

    /// The photo of the shot open after the one open, or before it, going round, as Next Format
    /// and Previous Format show it, stepping by shot alone; none for a shot of one photo.
    pub fn other_format(&self, forward: bool) -> Option<&Path> {
        if self.stepping() != Stepping::Shot || self.position().is_none() {
            return None;
        }
        let formats = self.formats();
        let count = formats.len();
        let at = formats.iter().position(|photo| *photo == self.path)?;
        if count < 2 {
            return None;
        }
        let to = if forward {
            (at + 1) % count
        } else {
            (at + count - 1) % count
        };
        Some(formats[to])
    }

    /// The other photos of the shot open, stepping by shot alone, which the format menu and Up
    /// and Down show in its place: what Fit draws of them is made ahead.
    pub fn other_formats(&self) -> Vec<&Path> {
        if self.stepping() != Stepping::Shot || self.position().is_none() {
            return Vec::new();
        }
        self.formats()
            .into_iter()
            .filter(|photo| *photo != self.path)
            .collect()
    }

    /// The photos shown, as indexes into `photos`: side by side, the shot; otherwise the photo
    /// open alone, stepping by shot too, where it's one photo of the shot.
    fn members(&self) -> Option<&[usize]> {
        self.position()?;
        let shot = &self.shots[self.index];
        if self.side_by_side {
            return Some(shot);
        }
        let open = shot
            .iter()
            .position(|&photo| self.photos[photo] == self.path)?;
        Some(&shot[open..=open])
    }

    /// The photo a step to the shot at `index` opens: its photo in the format kept, or else its
    /// first.
    fn lead(&self, index: usize) -> usize {
        let shot = &self.shots[index];
        self.format
            .as_ref()
            .and_then(|kept| {
                shot.iter()
                    .copied()
                    .find(|&photo| ImageFormat::from_path(&self.photos[photo]) == Some(kept.format))
            })
            .unwrap_or(shot[0])
    }

    fn is_shown(&self, path: &Path) -> bool {
        self.members()
            .is_some_and(|members| members.iter().any(|&photo| self.photos[photo] == path))
    }

    /// The shot `path` is in.
    fn shot_of(&self, path: &Path) -> Option<usize> {
        self.shots
            .iter()
            .position(|shot| shot.iter().any(|&photo| self.photos[photo] == path))
    }

    /// The shot of the photos named like `key`.
    fn shot_named(&self, key: &str) -> Option<usize> {
        self.shots.iter().position(|shot| self.keys[shot[0]] == key)
    }

    /// The size of the frame of the photo the zoom follows, as it shows, turned and cropped as
    /// it's edited: the one open, or if its size can't be read, the first of the others shown
    /// whose size can.
    pub fn dimensions(&self) -> Option<(u32, u32)> {
        self.whole_dimensions().map(|size| self.frame_of(size))
    }

    /// The upright size of the photo the zoom follows, whole, as [`ViewerState::dimensions`]
    /// picks it.
    pub fn whole_dimensions(&self) -> Option<(u32, u32)> {
        match self.sizes.get(&self.path)? {
            Some(size) => Some(*size),
            None => self.shot().into_iter().find_map(|path| self.size_of(path)),
        }
    }

    /// The upright size of a photo shown, once read.
    pub fn size_of(&self, path: &Path) -> Option<(u32, u32)> {
        self.sizes.get(path).copied().flatten()
    }

    /// One-based place and total for the status bar, or `None` if the photo is no longer listed.
    /// Side by side or stepping by shot, it counts the shots.
    pub fn position(&self) -> Option<(usize, usize)> {
        let shot = self.shots.get(self.index)?;
        shot.iter()
            .any(|&photo| self.photos[photo] == self.path)
            .then(|| (self.index + 1, self.shots.len()))
    }

    /// A refresh or re-sort keeps the current photo by path. If it disappeared, side by side or
    /// stepping by shot, another photo of its name takes its place, fitted: the one a step there
    /// would open, unless the photo is held. Otherwise its old place is kept: Next takes the shot
    /// that moved into that slot, Previous the one before it.
    pub fn update_entries(&mut self, entries: &[Entry]) {
        self.photos = photo_paths(entries);
        self.keys = self.photos.iter().map(|photo| shot_key(photo)).collect();
        self.shots = shots(&self.keys, self.steps_by_shot());
        if let Some(index) = self.shot_of(&self.path) {
            self.index = index;
        } else if self.steps_by_shot()
            && !self.held
            && let Some(index) = self.shot_named(&shot_key(&self.path))
        {
            self.index = index;
            self.path.clone_from(&self.photos[self.lead(index)]);
            self.zoom = Zoom::Fit;
            self.pan = (0.0, 0.0);
            self.forget_views();
        } else {
            self.reset_picture();
        }
        self.forget_others();
        self.relayout();
    }

    fn target_index(&self, step: Step) -> Option<usize> {
        let slot = self.index.min(self.shots.len());
        let target = match step {
            Step::First => 0,
            Step::Previous => slot.checked_sub(1)?,
            Step::Next => slot + usize::from(self.position().is_some()),
            Step::Last => self.shots.len().checked_sub(1)?,
        };
        let shot = self.shots.get(target)?;
        (!shot.iter().any(|&photo| self.photos[photo] == self.path)).then_some(target)
    }

    /// The photo a command would open, for its availability.
    pub fn destination(&self, step: Step) -> Option<&Path> {
        self.target_index(step)
            .map(|index| self.photos[self.lead(index)].as_path())
    }

    /// The photos a command would show, the one it opens first, for prefetching: side by side,
    /// the shot it goes to; otherwise the photo it opens alone. None if it goes nowhere.
    pub fn destination_shot(&self, step: Step) -> Vec<&Path> {
        let Some(index) = self.target_index(step) else {
            return Vec::new();
        };
        let lead = self.lead(index);
        let mut shown = vec![self.photos[lead].as_path()];
        if self.side_by_side {
            let others = self.shots[index].iter().filter(|&&photo| photo != lead);
            shown.extend(others.map(|&photo| self.photos[photo].as_path()));
        }
        shown
    }

    /// Opens the photo `step` goes to: the next or previous photo, or by shot, that shot's photo
    /// in the format kept, or its first.
    pub fn step(&mut self, step: Step) -> bool {
        let Some(index) = self.target_index(step) else {
            return false;
        };
        self.index = index;
        self.path.clone_from(&self.photos[self.lead(index)]);
        // Photo by photo, the format stepped to is the one shots open after.
        if !self.steps_by_shot() {
            self.format = KeptFormat::of(&self.path);
        }
        self.reset_picture();
        self.relayout();
        true
    }

    fn reset_picture(&mut self) {
        self.sizes.clear();
        self.zoom = Zoom::Fit;
        self.pan = (0.0, 0.0);
        self.forget_views();
    }

    /// Lets go of the sizes of photos no longer shown.
    fn forget_others(&mut self) {
        let shown: Vec<PathBuf> = self.shot().into_iter().map(Path::to_path_buf).collect();
        self.sizes.retain(|path, _| shown.contains(path));
    }

    /// Accept an upright source size only for a listed photo shown: a late result for one
    /// stepped past is ignored.
    pub fn set_dimensions(&mut self, path: &Path, width: u32, height: u32) {
        if width > 0 && height > 0 && self.is_shown(path) {
            self.sizes.insert(path.to_owned(), Some((width, height)));
            // A format switched to zoomed in is drawn where the one before it was.
            if path == self.path
                && let Some(view) = self.kept_view.take()
            {
                self.draw_where(view);
            }
            self.clamp_pan();
        }
    }

    /// Draws the photo open where `view` says another was: as large as it fits in that
    /// rectangle, within Fit and 1600%, with the same point of the shot in the middle. The next
    /// format switched to is drawn there too, while the zoom and pan stay as this leaves them.
    fn draw_where(&mut self, view: KeptView) {
        let Some(frame) = self.dimensions() else {
            return;
        };
        self.zoom_to(fitted_into(view.frame, view.scale, frame), None);
        // The pan is in the photo's own pixels, from the middle: as far, drawn as large.
        if let Some(scale) = self.scale()
            && scale > 0.0
        {
            let ratio = view.scale / scale;
            self.pan = (view.pan.0 * ratio, view.pan.1 * ratio);
        }
        self.clamp_pan();
        self.compared = Some(Compared {
            view,
            zoom: self.zoom,
            pan: self.pan,
        });
    }

    /// Notes that a photo shown has no size that can be read. If it's the one open, the zoom
    /// follows the first of the others that has one.
    pub fn set_unreadable(&mut self, path: &Path) {
        if self.is_shown(path) && self.size_of(path).is_none() {
            self.sizes.insert(path.to_owned(), None);
            if path == self.path {
                self.kept_view = None;
            }
            self.clamp_pan();
        }
    }

    pub fn resize(&mut self, width: f32, height: f32, display_scale: f32) {
        self.pane = [width, height, display_scale]
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
            .then_some(Viewport {
                width: f64::from(width),
                height: f64::from(height),
                display_scale: f64::from(display_scale),
                margin: 0.0,
            });
        self.relayout();
    }

    /// Fits the photos in a cell of the pane, as many as are shown, keeping the margin clear.
    fn relayout(&mut self) {
        let photos = self.members().map_or(1, <[usize]>::len);
        self.viewport = self
            .pane
            .and_then(|pane| cell_viewport(pane, photos))
            .map(|cell| Viewport {
                margin: self.margin,
                ..cell
            });
        self.clamp_pan();
    }

    /// The cell of each photo shown, in order.
    pub fn cells(&self) -> Vec<Cell> {
        match (self.pane, self.members()) {
            (Some(pane), Some(members)) => layout(pane, members.len()),
            _ => Vec::new(),
        }
    }

    /// The photo shown in the cell a point of the pane is in, or in the nearest cell; `None` until
    /// the pane is measured.
    pub fn photo_at(&self, x: f32, y: f32) -> Option<&Path> {
        let (x, y) = (f64::from(x), f64::from(y));
        let cells = self.cells();
        let nearest = (0..cells.len())
            .min_by(|&a, &b| cells[a].distance(x, y).total_cmp(&cells[b].distance(x, y)))?;
        self.shot().get(nearest).copied()
    }

    /// Follows photos renamed, given as their old paths with their new ones: the photo open stays
    /// open under its new name, with the size read for it. Their new names come with the
    /// entries, given to [`ViewerState::update_entries`] after.
    pub fn rename(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        for (old, new) in renamed {
            if self.path == *old {
                self.path.clone_from(new);
            }
            if let Some(size) = self.sizes.remove(old) {
                self.sizes.insert(new.clone(), size);
            }
        }
    }

    /// Where a point in the pane is in the cell it's in, or the nearest cell: the photos zoom
    /// around the same point of each.
    pub fn in_cell(&self, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = (f64::from(x), f64::from(y));
        let nearest = self
            .cells()
            .into_iter()
            .min_by(|a, b| a.distance(x, y).total_cmp(&b.distance(x, y)));
        match nearest {
            Some(cell) => ((x - cell.left) as f32, (y - cell.top) as f32),
            None => (x as f32, y as f32),
        }
    }

    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    /// Whether the photo is shown at 100%: one photo pixel to a screen pixel.
    pub fn is_actual_size(&self) -> bool {
        self.scale().is_some_and(|scale| (scale - 1.0).abs() < 1e-6)
    }

    pub fn can_zoom_in(&self) -> bool {
        self.scale().is_some_and(|scale| scale < MAX_ZOOM / 1.001)
    }

    /// Whether the photo is zoomed in past Fit, the farthest the viewer zooms out.
    pub fn can_zoom_out(&self) -> bool {
        self.zoom != Zoom::Fit && self.scale().is_some()
    }

    /// Whether the photo is larger than its cell, so it can be dragged.
    pub fn can_pan(&self) -> bool {
        let (Some(bounds), Some(viewport)) = (self.bounds(), self.viewport) else {
            return false;
        };
        bounds.width > viewport.width + 0.5 || bounds.height > viewport.height + 0.5
    }

    /// Physical pixels per photo pixel, including the magnification computed for Fit.
    pub fn scale(&self) -> Option<f64> {
        let viewport = self.viewport?;
        let dimensions = self.dimensions()?;
        Some(match self.zoom {
            Zoom::Fit => viewport.fit(dimensions),
            Zoom::Scale(scale) => f64::from(scale),
        })
    }

    fn logical_scale(&self) -> Option<f64> {
        Some(self.scale()? / self.viewport?.display_scale)
    }

    pub fn bounds(&self) -> Option<ImageBounds> {
        let viewport = self.viewport?;
        let (width, height) = self.dimensions()?;
        let scale = self.logical_scale()?;
        let (width, height) = (f64::from(width) * scale, f64::from(height) * scale);
        Some(ImageBounds {
            left: (viewport.width - width) / 2.0 + self.pan.0 * scale,
            top: (viewport.height - height) / 2.0 + self.pan.1 * scale,
            width,
            height,
        })
    }

    /// Where a photo shown is drawn in its cell, its frame as it's edited: in the rectangle of
    /// the photo the zoom follows, as large as it fits there, in the middle.
    pub fn bounds_of(&self, path: &Path) -> Option<ImageBounds> {
        let frame = self.frame_of(self.size_of(path)?);
        let lead = self.bounds()?;
        if Some(frame) == self.dimensions() {
            return Some(lead);
        }
        let scale = self.scale_for(frame)? / self.viewport?.display_scale;
        let (width, height) = (f64::from(frame.0) * scale, f64::from(frame.1) * scale);
        Some(ImageBounds {
            left: lead.left + (lead.width - width) / 2.0,
            top: lead.top + (lead.height - height) / 2.0,
            width,
            height,
        })
    }

    /// Physical pixels per pixel of a photo shown whose frame is `frame` in size: the zoom for one
    /// the size of the frame it follows, and for another, what fits it in that frame's rectangle.
    fn scale_for(&self, frame: (u32, u32)) -> Option<f64> {
        let lead = self.dimensions()?;
        let scale = self.scale()?;
        Some(if frame == lead {
            scale
        } else {
            fitted_into(lead, scale, frame)
        })
    }

    /// The same, at Fit.
    fn fit_for(&self, frame: (u32, u32)) -> Option<f64> {
        let lead = self.dimensions()?;
        let fit = self.viewport?.fit(lead);
        Some(if frame == lead {
            fit
        } else {
            fitted_into(lead, fit, frame)
        })
    }

    /// Keep the photo pixel under `anchor` at the same logical point, as far as the edges allow.
    /// A keyboard zoom has no anchor and keeps the pixel at the center. Any scale is
    /// taken; the ways the user zooms go through [`zoom_to`](Self::zoom_to).
    pub fn set_zoom(&mut self, zoom: Zoom, anchor: Option<(f32, f32)>) {
        if let Zoom::Scale(scale) = zoom
            && (!scale.is_finite() || scale <= 0.0)
        {
            return;
        }
        let before = self.logical_scale();
        self.zoom = zoom;
        if let (Some((x, y)), Some(viewport), Some(before), Some(after)) =
            (anchor, self.viewport, before, self.logical_scale())
            && x.is_finite()
            && y.is_finite()
        {
            let change = after.recip() - before.recip();
            self.pan.0 += (f64::from(x) - viewport.width / 2.0) * change;
            self.pan.1 += (f64::from(y) - viewport.height / 2.0) * change;
        }
        self.clamp_pan();
    }

    /// Zooms to `scale`, from Fit to 1600%: a scale at or below Fit's is Fit, which then follows
    /// the pane's size. The photo pixel under `anchor` stays put, as far as the edges allow.
    pub fn zoom_to(&mut self, scale: f64, anchor: Option<(f32, f32)>) {
        let (Some(viewport), Some(dimensions)) = (self.viewport, self.dimensions()) else {
            return;
        };
        if !scale.is_finite() {
            return;
        }
        let zoom = if scale <= viewport.fit(dimensions) * (1.0 + 1e-6) {
            Zoom::Fit
        } else {
            Zoom::Scale(scale.min(MAX_ZOOM) as f32)
        };
        self.set_zoom(zoom, anchor);
    }

    /// Zooms by `factor`, as a pinch does, within Fit and 1600%.
    pub fn zoom_by(&mut self, factor: f32, anchor: Option<(f32, f32)>) {
        if factor != 1.0
            && let Some(scale) = self.scale()
        {
            self.zoom_to(scale * f64::from(factor), anchor);
        }
    }

    /// Zooms in to the next of the zoom levels, as Zoom In does.
    pub fn zoom_in(&mut self, anchor: Option<(f32, f32)>) {
        if let Some(scale) = self.scale() {
            let next = ZOOM_STEPS
                .into_iter()
                .find(|&step| step > scale * 1.001)
                .unwrap_or(MAX_ZOOM);
            self.zoom_to(next, anchor);
        }
    }

    /// Zooms out to the zoom level before, or to Fit once that's as far, as Zoom Out does.
    pub fn zoom_out(&mut self, anchor: Option<(f32, f32)>) {
        if let Some(scale) = self.scale() {
            let next = ZOOM_STEPS
                .into_iter()
                .rev()
                .find(|&step| step < scale / 1.001)
                .unwrap_or(0.0);
            self.zoom_to(next, anchor);
        }
    }

    /// Zooms for a turn of the mouse wheel: `lines` as Windows counts them, up for in. Each notch
    /// zooms by a quarter, and a turn that would pass 100% stops there.
    pub fn zoom_wheel(&mut self, lines: f32, anchor: Option<(f32, f32)>) {
        let Some(scale) = self.scale() else {
            return;
        };
        if !lines.is_finite() {
            return;
        }
        let factor = WHEEL_NOTCH_ZOOM.powf(f64::from(lines) / LINES_PER_NOTCH);
        let mut target = (scale * factor).min(MAX_ZOOM);
        if (scale < 1.0 && target > 1.0) || (scale > 1.0 && target < 1.0) {
            target = 1.0;
        }
        self.zoom_to(target, anchor);
    }

    /// Switches between Fit and 100%, as a double-click does, keeping the pixel under `anchor`
    /// put. A photo no larger than the pane is at 100% when fitted, so nothing changes.
    pub fn toggle_actual_size(&mut self, anchor: Option<(f32, f32)>) {
        if self.zoom == Zoom::Fit {
            self.zoom_to(1.0, anchor);
        } else {
            self.set_zoom(Zoom::Fit, anchor);
        }
    }

    /// A drag moves the picture in the direction the pointer moved.
    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        if let Some(scale) = self.logical_scale()
            && dx.is_finite()
            && dy.is_finite()
        {
            self.pan.0 += f64::from(dx) / scale;
            self.pan.1 += f64::from(dy) / scale;
            self.clamp_pan();
        }
    }

    fn clamp_pan(&mut self) {
        if self.zoom == Zoom::Fit {
            self.pan = (0.0, 0.0);
            return;
        }
        let (Some((width, height)), Some(viewport), Some(scale)) =
            (self.dimensions(), self.viewport, self.logical_scale())
        else {
            return;
        };
        // Only the part that overflows an axis can pan. If it fits, that axis stays centered.
        let limit_x = ((f64::from(width) - viewport.width / scale) / 2.0).max(0.0);
        let limit_y = ((f64::from(height) - viewport.height / scale) / 2.0).max(0.0);
        self.pan.0 = self.pan.0.clamp(-limit_x, limit_x);
        self.pan.1 = self.pan.1.clamp(-limit_y, limit_y);
    }

    /// What to make of the photo the zoom follows, for a test: see
    /// [`picture_size_of`](Self::picture_size_of).
    #[cfg(test)]
    pub fn picture_size(&self) -> Option<PictureSize> {
        self.picture_size_for(self.whole_dimensions()?)
    }

    /// At or below fit, request just the displayed size of a photo shown. Zooming past fit asks
    /// for full detail rather than a fresh decode at every wheel step. Compare whole device
    /// pixels: rounding a Fit scale to the input's precision needn't trigger a full decode. The
    /// picture is of the whole photo, upright, at the scale its frame is drawn at, so the part a
    /// crop keeps is as sharp as the frame needs.
    pub fn picture_size_of(&self, path: &Path) -> Option<PictureSize> {
        self.picture_size_for(self.size_of(path)?)
    }

    fn picture_size_for(&self, whole: (u32, u32)) -> Option<PictureSize> {
        let frame = self.frame_of(whole);
        let fitted = long_side_at(whole, self.fit_for(frame)?);
        let scale = self.scale_for(frame)?;
        let drawn = long_side_at(whole, scale);
        if self.zoom != Zoom::Fit && (drawn > fitted || scale >= 1.0) {
            return Some(PictureSize::Full(
                whole.0.max(whole.1).min(MAX_TEXTURE_SIDE),
            ));
        }
        Some(PictureSize::Fitted(drawn.min(MAX_TEXTURE_SIDE)))
    }

    /// What the photo the zoom follows takes, for a test: see
    /// [`drawn_side_of`](Self::drawn_side_of).
    #[cfg(test)]
    pub fn drawn_side(&self) -> Option<u32> {
        self.drawn_side_for(self.whole_dimensions()?)
    }

    /// The screen pixels the longer side of a photo shown, whole and upright, takes at the scale
    /// its frame is drawn at, up to its own pixels: what a picture of it needs to look sharp.
    pub fn drawn_side_of(&self, path: &Path) -> Option<u32> {
        self.drawn_side_for(self.size_of(path)?)
    }

    fn drawn_side_for(&self, whole: (u32, u32)) -> Option<u32> {
        let scale = self.scale_for(self.frame_of(whole))?;
        Some(long_side_at(whole, scale).min(MAX_TEXTURE_SIDE))
    }

    /// The screen pixels the longer side of another photo of `dimensions` would take at Fit in a
    /// cell of this pane, split for `photos` photos: what a picture of it made ahead of a step
    /// there needs, or more, for one of another shape than the photo open there.
    pub fn fit_side(&self, dimensions: (u32, u32), photos: usize) -> Option<u32> {
        if dimensions.0 == 0 || dimensions.1 == 0 {
            return None;
        }
        let fit = cell_viewport(self.pane?, photos)?.fit(dimensions);
        Some(long_side_at(dimensions, fit).min(MAX_TEXTURE_SIDE))
    }
}

fn photo_paths(entries: &[Entry]) -> Vec<PathBuf> {
    entries
        .iter()
        .filter(|entry| entry.is_image())
        .map(|entry| entry.path.clone())
        .collect()
}

/// What the viewer steps through among the photos whose `shot_key`s are `keys`, as indexes, in
/// the order of their first photos: `by_name`, the photos of each name; otherwise each photo
/// alone.
fn shots(keys: &[String], by_name: bool) -> Vec<Vec<usize>> {
    if !by_name {
        return (0..keys.len()).map(|photo| vec![photo]).collect();
    }
    let mut shots: Vec<Vec<usize>> = Vec::new();
    let mut named: HashMap<&str, usize> = HashMap::new();
    for (photo, key) in keys.iter().enumerate() {
        match named.entry(key.as_str()) {
            Slot::Occupied(shot) => shots[*shot.get()].push(photo),
            Slot::Vacant(slot) => {
                slot.insert(shots.len());
                shots.push(vec![photo]);
            }
        }
    }
    shots
}

/// The cells `count` photos take in `pane`, in rows from the top left: as many columns as rows,
/// or one more, and the other way round in a pane taller than wide. A photo alone has the whole
/// pane; more get cells of the same whole number of screen pixels, a thin gap apart, with what's
/// left over shared out around them.
fn layout(pane: Viewport, count: usize) -> Vec<Cell> {
    if count <= 1 {
        return vec![Cell {
            left: 0.0,
            top: 0.0,
            width: pane.width,
            height: pane.height,
        }];
    }
    let longer = (1..=count).find(|n| n * n >= count).unwrap_or(count);
    let shorter = count.div_ceil(longer);
    let (columns, rows) = if pane.height > pane.width {
        (shorter, longer)
    } else {
        (longer, shorter)
    };
    let scale = pane.display_scale;
    let gap = (CELL_GAP * scale).round().max(1.0);
    // A cell's length and where the first starts, in screen pixels.
    let split = |length: f64, cells: usize| {
        let cells = cells as f64;
        let room = (length * scale).floor() - gap * (cells - 1.0);
        let cell = (room / cells).floor().max(0.0);
        (cell, ((room - cell * cells) / 2.0).floor())
    };
    let (width, left) = split(pane.width, columns);
    let (height, top) = split(pane.height, rows);
    (0..count)
        .map(|at| {
            let (column, row) = ((at % columns) as f64, (at / columns) as f64);
            Cell {
                left: (left + column * (width + gap)) / scale,
                top: (top + row * (height + gap)) / scale,
                width: width / scale,
                height: height / scale,
            }
        })
        .collect()
}

/// A cell of `pane` split for `count` photos, unless that leaves no room.
fn cell_viewport(pane: Viewport, count: usize) -> Option<Viewport> {
    let cell = layout(pane, count).into_iter().next()?;
    (cell.width > 0.0 && cell.height > 0.0).then_some(Viewport {
        width: cell.width,
        height: cell.height,
        display_scale: pane.display_scale,
        margin: 0.0,
    })
}

/// The scale that fits a photo of `size` in the rectangle a photo of `lead` takes at `scale`.
fn fitted_into(lead: (u32, u32), scale: f64, size: (u32, u32)) -> f64 {
    let across = f64::from(lead.0) * scale / f64::from(size.0);
    let down = f64::from(lead.1) * scale / f64::from(size.1);
    across.min(down)
}

/// Device pixels needed on the longer side, without decoding beyond native resolution.
fn long_side_at((width, height): (u32, u32), scale: f64) -> u32 {
    let pixels = f64::from(width.max(height)) * scale.min(1.0);
    (pixels.round() as u32).max(1)
}

#[cfg(test)]
mod tests {
    use imangoe_core::browse::EntryKind;
    use imangoe_core::format::ImageFormat;

    use super::*;

    const PHOTO: &str = "current.ARW";

    fn entries(names: &[&str]) -> Vec<Entry> {
        names
            .iter()
            .map(|&name| {
                let path = PathBuf::from(name);
                let kind =
                    ImageFormat::from_path(&path).map_or(EntryKind::Folder, EntryKind::Image);
                Entry {
                    path,
                    kind,
                    name: name.to_owned(),
                    size: None,
                    modified: None,
                }
            })
            .collect()
    }

    fn viewing(width: u32, height: u32, dpi: f32) -> ViewerState {
        let path = Path::new(PHOTO);
        let mut state = ViewerState::open(&entries(&[PHOTO]), path, false).unwrap();
        state.set_dimensions(path, width, height);
        state.resize(800.0, 600.0, dpi);
        state
    }

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    /// Read back the source pixel at a viewport point from the rectangle the UI would paint.
    fn pixel_at(state: &ViewerState, x: f64, y: f64) -> (f64, f64) {
        let bounds = state.bounds().unwrap();
        let (width, height) = state.dimensions().unwrap();
        (
            (x - bounds.left) * f64::from(width) / bounds.width,
            (y - bounds.top) * f64::from(height) / bounds.height,
        )
    }

    #[test]
    fn opens_and_steps_only_among_photos_in_the_given_order() {
        let listing = entries(&[
            "Subfolder",
            "shot.HIF",
            "Another folder",
            "shot.ARW",
            "a.png",
        ]);
        assert!(ViewerState::open(&listing, Path::new("Subfolder"), false).is_none());
        assert!(ViewerState::open(&listing, Path::new("missing.jpg"), false).is_none());
        assert!(ViewerState::open(&[], Path::new(PHOTO), false).is_none());
        let mut state = ViewerState::open(&listing, Path::new("shot.ARW"), false).unwrap();
        assert_eq!(state.position(), Some((2, 3)));
        assert_eq!(
            state.destination(Step::Previous),
            Some(Path::new("shot.HIF"))
        );
        assert_eq!(state.destination(Step::Next), Some(Path::new("a.png")));

        assert!(state.step(Step::Last));
        assert_eq!(state.path(), Path::new("a.png"));
        assert_eq!(state.position(), Some((3, 3)));
        state.resize(800.0, 600.0, 1.5);
        state.set_dimensions(Path::new("a.png"), 2400, 1600);
        state.set_zoom(Zoom::Scale(1.0), None);
        assert!(!state.step(Step::Next));
        assert!(!state.step(Step::Last));
        assert_eq!(state.zoom(), Zoom::Scale(1.0));

        assert!(state.step(Step::First));
        assert_eq!(state.position(), Some((1, 3)));
        assert_eq!(state.zoom(), Zoom::Fit);
        state.set_dimensions(Path::new("a.png"), 2400, 1600); // Late result for the old path.
        assert!(state.picture_size().is_none());
        assert!(!state.step(Step::Previous));
        assert!(!state.step(Step::First));
        assert!(state.step(Step::Next));
        assert_eq!(state.path(), Path::new("shot.ARW"));
        assert!(state.step(Step::Previous));
        assert_eq!(state.path(), Path::new("shot.HIF"));
    }

    #[test]
    fn a_relisting_follows_the_path_or_keeps_the_gap_where_it_was() {
        let mut state = viewing(2000, 1500, 1.0);
        state.set_zoom(Zoom::Scale(1.0), None);
        state.pan_by(120.0, -65.0);
        let bounds = state.bounds();
        state.update_entries(&entries(&["c.jpg", "b.jpg", PHOTO, "a.jpg"]));
        assert_eq!(state.bounds(), bounds);
        assert_eq!(state.position(), Some((3, 4)));

        state.update_entries(&entries(&["c.jpg", "b.jpg", "a.jpg"]));
        assert_eq!(state.path(), Path::new(PHOTO));
        assert_eq!(state.position(), None);
        state.set_dimensions(Path::new(PHOTO), 20, 10);
        assert_eq!(state.bounds(), None);
        assert_eq!(state.destination(Step::Previous), Some(Path::new("b.jpg")));
        assert_eq!(state.destination(Step::Next), Some(Path::new("a.jpg")));
        state.update_entries(&[]);
        assert!(!state.step(Step::Last));
        state.update_entries(&entries(&["b.jpg"]));
        assert!(!state.step(Step::Next));
        assert!(state.step(Step::Previous));
        assert_eq!(state.position(), Some((1, 1)));
    }

    #[test]
    fn fit_centers_both_orientations_and_100_percent_means_device_pixels() {
        for dpi in [1.0, 1.5] {
            let mut state = viewing(2000, 1000, dpi);
            let d = f64::from(dpi);
            assert_eq!(state.zoom(), Zoom::Fit);
            close(state.scale().unwrap(), 0.4 * d);
            let fitted = state.bounds().unwrap();
            close(fitted.left, 0.0);
            close(fitted.top, 100.0);
            close(fitted.width, 800.0);
            close(fitted.height, 400.0);
            assert_eq!(
                state.picture_size(),
                Some(PictureSize::Fitted((800.0 * d) as u32))
            );

            // An explicit scale indistinguishable from Fit in device pixels can reuse the fit.
            state.set_zoom(Zoom::Scale(state.scale().unwrap() as f32), None);
            assert_eq!(
                state.picture_size(),
                Some(PictureSize::Fitted((800.0 * d) as u32))
            );

            state.set_zoom(Zoom::Scale(1.0), None);
            let native = state.bounds().unwrap();
            close(native.width * d, 2000.0);
            close(native.height * d, 1000.0);
            close(native.left + native.width / 2.0, 400.0);

            let portrait = viewing(1000, 2000, dpi).bounds().unwrap();
            close(portrait.left, 250.0);
            close(portrait.top, 0.0);
            close(portrait.height, 600.0);
            let small = viewing(120, 80, dpi);
            assert_eq!(small.scale(), Some(1.0));
            let bounds = small.bounds().unwrap();
            close(bounds.width * d, 120.0);
            close(bounds.height * d, 80.0);
            close(bounds.left * 2.0 + bounds.width, 800.0);
            close(bounds.top * 2.0 + bounds.height, 600.0);
        }
    }

    #[test]
    fn pointer_zoom_keeps_its_pixel_and_keyboard_zoom_keeps_the_center() {
        for dpi in [1.0, 1.5] {
            let mut state = viewing(2400, 1800, dpi);
            let under_pointer = pixel_at(&state, 170.0, 425.0);
            state.set_zoom(Zoom::Scale(1.0), Some((170.0, 425.0)));
            let after = pixel_at(&state, 170.0, 425.0);
            close(after.0, under_pointer.0);
            close(after.1, under_pointer.1);

            let middle = pixel_at(&state, 400.0, 300.0);
            state.zoom_by(2.0, None);
            assert_eq!(state.zoom(), Zoom::Scale(2.0));
            let after = pixel_at(&state, 400.0, 300.0);
            close(after.0, middle.0);
            close(after.1, middle.1);
            state.set_zoom(Zoom::Fit, None);
            assert_eq!(pixel_at(&state, 400.0, 300.0), (1200.0, 900.0));
        }
    }

    #[test]
    fn dragging_follows_the_pointer_only_on_axes_that_overflow() {
        for dpi in [1.0, 1.5] {
            let mut state = viewing(3000, 300, dpi);
            state.set_zoom(Zoom::Scale(1.0), None);
            let initial = state.bounds().unwrap();
            state.pan_by(75.0, -90.0);
            let dragged = state.bounds().unwrap();
            close(dragged.left - initial.left, 75.0);
            close(dragged.top, initial.top);
            state.pan_by(10_000.0, 0.0);
            close(state.bounds().unwrap().left, 0.0);
            state.pan_by(-20_000.0, 0.0);
            let end = state.bounds().unwrap();
            close(end.left + end.width, 800.0);

            let mut tall = viewing(200, 3000, dpi);
            tall.set_zoom(Zoom::Scale(1.0), None);
            tall.pan_by(10_000.0, 10_000.0);
            let top = tall.bounds().unwrap();
            close(top.top, 0.0);
            close(top.left * 2.0 + top.width, 800.0);
            tall.pan_by(0.0, -20_000.0);
            let bottom = tall.bounds().unwrap();
            close(bottom.top + bottom.height, 600.0);
        }
    }

    #[test]
    fn resizing_and_changing_dpi_refit_or_keep_the_same_center_pixel() {
        let mut state = viewing(4000, 3000, 1.0);
        state.resize(1000.0, 300.0, 1.5);
        assert_eq!(state.picture_size(), Some(PictureSize::Fitted(600)));
        let fit = state.bounds().unwrap();
        close(fit.left, 300.0);
        close(fit.top, 0.0);

        state.set_zoom(Zoom::Scale(1.0), None);
        state.pan_by(125.0, -40.0);
        let center = pixel_at(&state, 500.0, 150.0);
        state.resize(0.0, 0.0, 1.0); // No drawable area between layouts.
        assert!(state.bounds().is_none());
        assert!(state.picture_size().is_none());
        state.resize(700.0, 900.0, 1.0);
        assert_eq!(state.scale(), Some(1.0));
        assert_eq!(pixel_at(&state, 350.0, 450.0), center);
        state.resize(6000.0, 6000.0, 1.5);
        let centered = pixel_at(&state, 3000.0, 3000.0);
        close(centered.0, 2000.0);
        close(centered.1, 1500.0);
    }

    #[test]
    fn requests_a_fit_or_full_detail() {
        for dpi in [1.0, 1.5] {
            let mut state = viewing(6192, 4128, dpi);
            state.resize(1920.0 / dpi, 1080.0 / dpi, dpi);
            let fit = state.picture_size().unwrap();
            assert_eq!(fit, PictureSize::Fitted(1620));
            assert!(fit.covered_by(1616));
            assert!(!fit.covered_by(774));
            assert_eq!(state.drawn_side(), Some(1620));
            // Another photo would take as much at Fit, or less turned on its side.
            assert_eq!(state.fit_side((6192, 4128), 1), Some(1620));
            assert_eq!(state.fit_side((4128, 6192), 1), Some(1080));

            state.set_zoom(Zoom::Scale(0.125), None);
            assert_eq!(state.picture_size(), Some(PictureSize::Fitted(774)));
            state.set_zoom(Zoom::Scale(0.4), None);
            let full = state.picture_size().unwrap();
            assert_eq!(full, PictureSize::Full(6192));
            assert!(!full.covered_by(6191));
            assert!(full.covered_by(6192));
            assert_eq!(state.drawn_side(), Some(2477));
            state.set_zoom(Zoom::Scale(4.0), None);
            assert_eq!(state.picture_size(), Some(full));
            // Never more than the photo has.
            assert_eq!(state.drawn_side(), Some(6192));
            // Zoomed in or not, another photo is asked for as Fit would draw it.
            assert_eq!(state.fit_side((6192, 4128), 1), Some(1620));
        }
        assert!(PictureSize::Fitted(1000).covered_by(980));
        assert!(!PictureSize::Fitted(1000).covered_by(979));
    }

    #[test]
    fn an_edits_frame_is_fitted_and_its_pictures_are_of_the_whole_photo() {
        use imangoe_core::geometry::{Crop, Turn};

        let mut state = viewing(6192, 4128, 1.0);
        state.resize(1920.0, 1080.0, 1.0);
        state.set_zoom(Zoom::Scale(0.5), None);
        // Turned a quarter and cropped to the middle half each way: 2064 by 3096.
        let geometry = Geometry {
            turn: Turn::new(1, false),
            crop: Crop {
                left: 0.25,
                top: 0.25,
                right: 0.75,
                bottom: 0.75,
            },
        };

        assert!(state.set_frame(geometry, 0.0));

        assert_eq!(state.zoom(), Zoom::Fit, "a new frame starts at Fit");
        assert_eq!(state.dimensions(), Some((2064, 3096)));
        assert_eq!(state.whole_dimensions(), Some((6192, 4128)));
        // The frame fills the pane's height: 1080 of its 3096.
        let bounds = state.bounds().unwrap();
        close(bounds.height, 1080.0);
        close(bounds.width, 720.0);
        close(bounds.left, 600.0);
        // At that scale the whole photo would be 2160 long, which its pictures are made for.
        assert_eq!(state.picture_size(), Some(PictureSize::Fitted(2160)));
        assert_eq!(state.drawn_side(), Some(2160));
        assert!(!state.set_frame(geometry, 0.0), "the same again");

        // A margin keeps room around it, the frame staying in the middle.
        assert!(state.set_frame(geometry, 40.0));
        let bounds = state.bounds().unwrap();
        close(bounds.height, 1000.0);
        close(bounds.top, 40.0);
        assert!(!state.can_pan());
        // Back to the whole photo.
        state.set_frame(Geometry::default(), 0.0);
        assert_eq!(state.dimensions(), Some((6192, 4128)));
        assert_eq!(state.picture_size(), Some(PictureSize::Fitted(1620)));
    }

    #[test]
    fn texture_limit_does_not_change_the_original_photo_geometry() {
        let mut state = viewing(40_000, 20_000, 1.5);
        state.set_zoom(Zoom::Scale(1.0), None);
        assert_eq!(state.picture_size(), Some(PictureSize::Full(16_384)));
        assert_eq!(state.drawn_side(), Some(16_384));
        close(state.bounds().unwrap().width * 1.5, 40_000.0);
        state.set_zoom(Zoom::Fit, None);
        assert_eq!(state.drawn_side(), Some(1200));
        assert_eq!(state.fit_side((40_000, 20_000), 1), Some(1200));
    }

    #[test]
    fn waits_for_valid_dimensions_and_layout_in_either_order() {
        let path = Path::new(PHOTO);
        let mut state = ViewerState::open(&entries(&[PHOTO]), path, false).unwrap();
        state.resize(800.0, 600.0, 1.5);
        state.set_dimensions(path, 0, 300);
        assert!(state.scale().is_none());
        state.set_dimensions(path, 1000, 500);
        state.zoom_by(f32::NAN, None);
        state.set_zoom(Zoom::Scale(0.0), None);
        state.pan_by(f32::INFINITY, 10.0);
        assert_eq!(state.zoom(), Zoom::Fit);
        assert_eq!(state.fit_side((0, 300), 1), None);
        state.resize(800.0, 600.0, 0.0);
        assert!(state.bounds().is_none());
        state.resize(0.1, 0.1, 1.0);
        assert_eq!(state.picture_size(), Some(PictureSize::Fitted(1)));
    }

    #[test]
    fn steps_through_the_zoom_levels_between_fit_and_1600_percent() {
        for dpi in [1.0, 1.5] {
            // In the 800 by 600 pane, Fit is 13.3% at 1x and 20% at 1.5x.
            let mut state = viewing(6000, 4000, dpi);
            let fit = state.scale().unwrap();
            assert!(state.can_zoom_in());
            assert!(!state.can_zoom_out());

            state.zoom_in(None);
            let first = ZOOM_STEPS.into_iter().find(|&step| step > fit).unwrap();
            close(state.scale().unwrap(), first);
            assert!(state.can_zoom_out());
            // The level below is smaller than Fit, so Zoom Out goes to Fit, and stops there.
            state.zoom_out(None);
            assert_eq!(state.zoom(), Zoom::Fit);
            state.zoom_out(None);
            assert_eq!(state.zoom(), Zoom::Fit);

            for _ in 0..30 {
                state.zoom_in(None);
            }
            close(state.scale().unwrap(), 16.0);
            assert!(!state.can_zoom_in());
            state.zoom_out(None);
            close(state.scale().unwrap(), 12.0);
        }
    }

    #[test]
    fn the_wheel_zooms_by_a_quarter_a_notch_and_stops_at_100_percent() {
        for dpi in [1.0, 1.5] {
            let mut state = viewing(6000, 4000, dpi);
            let fit = state.scale().unwrap();

            state.zoom_wheel(3.0, None);
            close(state.scale().unwrap(), fit * 1.25);
            state.zoom_wheel(-3.0, None);
            assert_eq!(state.zoom(), Zoom::Fit);

            // Notch by notch, it comes to rest on 100% rather than passing it.
            while state.scale().unwrap() < 1.0 {
                state.zoom_wheel(3.0, None);
            }
            assert!(state.is_actual_size());
            state.zoom_wheel(3.0, None);
            close(state.scale().unwrap(), 1.25);
            state.zoom_wheel(-6.0, None);
            assert!(state.is_actual_size());

            // However far it's turned, it stays within Fit and 1600%.
            state.zoom_wheel(-300.0, None);
            assert_eq!(state.zoom(), Zoom::Fit);
            state.zoom_wheel(300.0, None);
            assert!(state.is_actual_size());
            state.zoom_wheel(3000.0, None);
            close(state.scale().unwrap(), 16.0);
            state.zoom_wheel(f32::NAN, None);
            close(state.scale().unwrap(), 16.0);
        }
    }

    #[test]
    fn a_double_click_switches_between_fit_and_100_percent_at_its_point() {
        for dpi in [1.0, 1.5] {
            let mut state = viewing(6000, 4000, dpi);
            let under = pixel_at(&state, 300.0, 200.0);

            state.toggle_actual_size(Some((300.0, 200.0)));
            assert!(state.is_actual_size());
            let after = pixel_at(&state, 300.0, 200.0);
            close(after.0, under.0);
            close(after.1, under.1);

            state.toggle_actual_size(Some((300.0, 200.0)));
            assert_eq!(state.zoom(), Zoom::Fit);

            // A photo no larger than the pane is at 100% when fitted already.
            let mut small = viewing(300, 200, dpi);
            small.toggle_actual_size(Some((10.0, 10.0)));
            assert_eq!(small.zoom(), Zoom::Fit);
            assert!(small.is_actual_size());
        }
    }

    #[test]
    fn only_a_photo_larger_than_the_pane_can_be_dragged() {
        let mut state = viewing(6000, 4000, 1.0);
        assert!(!state.can_pan());

        state.zoom_in(None);
        assert!(state.can_pan());
        assert!(!viewing(300, 200, 1.0).can_pan());
    }

    /// The photos at these paths, as `shot` gives them.
    fn paths<'a>(names: &[&'a str]) -> Vec<&'a Path> {
        names.iter().map(|name| Path::new(*name)).collect()
    }

    #[test]
    fn side_by_side_shows_the_photos_of_a_name_and_steps_from_name_to_name() {
        let listing = entries(&[
            "Selects", "DSC1.ARW", "DSC1.HIF", "DSC2.ARW", "dsc2.jpg", "DSC3.HIF",
        ]);
        let mut state = ViewerState::open(&listing, Path::new("DSC1.HIF"), true).unwrap();
        assert_eq!(state.shot(), paths(&["DSC1.ARW", "DSC1.HIF"]));
        assert_eq!(state.path(), Path::new("DSC1.HIF"));
        assert_eq!(state.position(), Some((1, 3)));
        assert_eq!(state.destination(Step::Previous), None);
        assert_eq!(state.destination(Step::Next), Some(Path::new("DSC2.ARW")));
        assert_eq!(
            state.destination_shot(Step::Next),
            paths(&["DSC2.ARW", "dsc2.jpg"])
        );
        assert!(state.destination_shot(Step::First).is_empty());

        // A step opens the first photo of the next name, whatever the case of its letters.
        assert!(state.step(Step::Next));
        assert_eq!(state.path(), Path::new("DSC2.ARW"));
        assert_eq!(state.shot(), paths(&["DSC2.ARW", "dsc2.jpg"]));
        assert_eq!(state.position(), Some((2, 3)));
        // A size read late for a photo stepped past doesn't count.
        state.set_dimensions(Path::new("DSC1.HIF"), 6192, 4128);
        assert_eq!(state.size_of(Path::new("DSC1.HIF")), None);

        assert!(state.step(Step::Last));
        assert_eq!(state.shot(), paths(&["DSC3.HIF"]));
        assert!(!state.step(Step::Next));
        // The first name opens on its HIF again, the format opened, which DSC2 has none of.
        assert!(state.step(Step::First));
        assert_eq!(state.path(), Path::new("DSC1.HIF"));
        assert_eq!(state.shot(), paths(&["DSC1.ARW", "DSC1.HIF"]));

        // Alone, each photo is a step of its own again, and the place counts photos.
        state.set_side_by_side(false);
        assert_eq!(state.shot(), paths(&["DSC1.HIF"]));
        assert_eq!(state.position(), Some((2, 5)));
        assert_eq!(state.destination(Step::Next), Some(Path::new("DSC2.ARW")));
    }

    #[test]
    fn a_name_is_one_step_wherever_its_photos_are_sorted() {
        // Sorted by type, the photos of a pair are apart.
        let listing = entries(&["a.ARW", "b.ARW", "a.HIF", "b.HIF", "c.png"]);
        let mut state = ViewerState::open(&listing, Path::new("b.HIF"), true).unwrap();
        assert_eq!(state.shot(), paths(&["b.ARW", "b.HIF"]));
        assert_eq!(state.position(), Some((2, 3)));

        // The name before opens on its HIF, the format opened, its photos shown in the browser's
        // order.
        assert!(state.step(Step::Previous));
        assert_eq!(state.path(), Path::new("a.HIF"));
        assert_eq!(state.shot(), paths(&["a.ARW", "a.HIF"]));
        assert_eq!(state.destination(Step::Next), Some(Path::new("b.HIF")));
        // What's made ahead of a step there starts with the photo it opens.
        assert_eq!(
            state.destination_shot(Step::Next),
            paths(&["b.HIF", "b.ARW"])
        );
        assert!(state.step(Step::Last));
        assert_eq!(state.path(), Path::new("c.png"));
        assert_eq!(state.position(), Some((3, 3)));
    }

    #[test]
    fn switching_side_by_side_keeps_the_photo_its_zoom_and_the_pixel_in_the_middle() {
        let listing = entries(&["DSC1.ARW", "DSC1.HIF"]);
        let path = Path::new("DSC1.ARW");
        let mut state = ViewerState::open(&listing, path, false).unwrap();
        state.set_dimensions(path, 6000, 4000);
        state.resize(1000.0, 600.0, 1.0);
        state.set_zoom(Zoom::Scale(1.0), None);
        state.pan_by(120.0, -65.0);
        let middle = pixel_at(&state, 500.0, 300.0);

        // Two cells of 499 by 600: the middle of each shows what the pane's did.
        state.set_side_by_side(true);
        assert_eq!(state.shot(), paths(&["DSC1.ARW", "DSC1.HIF"]));
        assert_eq!(state.zoom(), Zoom::Scale(1.0));
        let center = pixel_at(&state, 249.5, 300.0);
        close(center.0, middle.0);
        close(center.1, middle.1);
        // The HIF's size isn't known yet, so it isn't drawn.
        assert!(state.bounds_of(Path::new("DSC1.HIF")).is_none());

        state.set_side_by_side(false);
        assert_eq!(state.zoom(), Zoom::Scale(1.0));
        let back = pixel_at(&state, 500.0, 300.0);
        close(back.0, middle.0);
        close(back.1, middle.1);
    }

    #[test]
    fn another_photo_shown_can_be_the_one_open_keeping_the_same_part_in_view() {
        let listing = entries(&["DSC1.ARW", "DSC1.JPG", "DSC2.ARW"]);
        let (arw, jpg) = (Path::new("DSC1.ARW"), Path::new("DSC1.JPG"));
        let mut state = ViewerState::open(&listing, arw, true).unwrap();
        state.set_dimensions(arw, 6000, 4000);
        state.set_dimensions(jpg, 3000, 2000);
        state.resize(1000.0, 600.0, 1.0);
        assert_eq!(state.formats(), paths(&["DSC1.ARW", "DSC1.JPG"]));
        state.set_zoom(Zoom::Scale(1.0), None);
        state.pan_by(120.0, -65.0);
        let drawn = state.bounds_of(jpg).unwrap();

        assert!(state.open_shown(jpg));

        // The JPEG, half the pixels, was drawn at 200% in the ARW's place, and stays so.
        assert_eq!(state.path(), jpg);
        assert_eq!(state.zoom(), Zoom::Scale(2.0));
        let now = state.bounds().unwrap();
        for (now, drawn) in [
            (now.left, drawn.left),
            (now.top, drawn.top),
            (now.width, drawn.width),
            (now.height, drawn.height),
        ] {
            close(now, drawn);
        }
        assert!(!state.open_shown(jpg), "open already");
        assert!(!state.open_shown(Path::new("DSC2.ARW")), "not shown");

        // Alone, it's the photo shown, and its formats are still its name's.
        state.set_side_by_side(false);
        assert_eq!(state.shot(), paths(&["DSC1.JPG"]));
        assert_eq!(state.formats(), paths(&["DSC1.ARW", "DSC1.JPG"]));
        assert_eq!(state.position(), Some((2, 3)));
    }

    /// Splits a pane for `count` photos.
    fn split(width: f64, height: f64, scale: f64, count: usize) -> Vec<Cell> {
        let pane = Viewport {
            width,
            height,
            display_scale: scale,
            margin: 0.0,
        };
        layout(pane, count)
    }

    #[test]
    fn splits_the_pane_into_cells_of_whole_screen_pixels() {
        // A photo alone has the whole pane, as it was.
        let whole = Cell {
            left: 0.0,
            top: 0.0,
            width: 800.5,
            height: 600.0,
        };
        assert_eq!(split(800.5, 600.0, 1.0, 1), [whole]);
        // Two side by side, 2 pixels apart.
        let pair = split(1000.0, 600.0, 1.0, 2);
        assert_eq!(
            pair,
            [
                Cell {
                    left: 0.0,
                    top: 0.0,
                    width: 499.0,
                    height: 600.0,
                },
                Cell {
                    left: 501.0,
                    top: 0.0,
                    width: 499.0,
                    height: 600.0,
                },
            ]
        );
        // In a pane taller than wide, one above the other.
        let tall = split(600.0, 1000.0, 1.0, 2);
        assert_eq!((tall[1].left, tall[1].top), (0.0, 501.0));

        // Columns and rows for 2 to 7 photos, wide and tall.
        let shape = |cells: &[Cell]| {
            let columns = cells.iter().filter(|cell| cell.top == cells[0].top).count();
            let rows = cells
                .iter()
                .filter(|cell| cell.left == cells[0].left)
                .count();
            (columns, rows)
        };
        let wide = [(2, 1), (2, 2), (2, 2), (3, 2), (3, 2), (3, 3)];
        for (count, expected) in (2..=7).zip(wide) {
            assert_eq!(
                shape(&split(1000.0, 600.0, 1.0, count)),
                expected,
                "{count}"
            );
            let turned = (expected.1, expected.0);
            assert_eq!(shape(&split(600.0, 1000.0, 1.0, count)), turned, "{count}");
        }

        for scale in [1.0, 1.25, 1.5, 2.0] {
            for count in 2..=7 {
                let cells = split(1001.3, 655.0, scale, count);
                let first = cells[0];
                for cell in &cells {
                    // The same size, on whole screen pixels, within the pane.
                    assert_eq!((cell.width, cell.height), (first.width, first.height));
                    for edge in [cell.left, cell.top, cell.width, cell.height] {
                        let pixels = edge * scale;
                        assert!((pixels - pixels.round()).abs() < 1e-9, "{edge} at {scale}");
                    }
                    assert!(cell.left >= 0.0 && cell.top >= 0.0);
                    assert!(cell.left + cell.width <= 1001.3 + 1e-9);
                    assert!(cell.top + cell.height <= 655.0 + 1e-9);
                }
                // The gap apart, in whole screen pixels.
                for (a, b) in cells.iter().zip(&cells[1..]) {
                    if a.top == b.top {
                        let gap = (b.left - a.left - a.width) * scale;
                        assert!((gap - (CELL_GAP * scale).round()).abs() < 1e-9);
                    }
                }
            }
        }
    }

    #[test]
    fn a_point_between_cells_belongs_to_the_nearest() {
        let listing = entries(&["DSC1.ARW", "DSC1.HIF"]);
        let mut state = ViewerState::open(&listing, Path::new("DSC1.ARW"), true).unwrap();
        // Before the pane is measured, points stay as they are.
        assert_eq!(state.in_cell(600.0, 50.0), (600.0, 50.0));
        state.resize(1000.0, 600.0, 1.0);

        assert_eq!(state.in_cell(100.0, 50.0), (100.0, 50.0));
        assert_eq!(state.in_cell(601.0, 50.0), (100.0, 50.0));
        // The cells end at 499 and start again at 501.
        assert_eq!(state.in_cell(499.5, 50.0), (499.5, 50.0));
        assert_eq!(state.in_cell(500.75, 50.0), (-0.25, 50.0));
    }

    #[test]
    fn the_other_photos_of_a_name_are_drawn_in_the_rectangle_of_the_one_open() {
        let listing = entries(&["DSC1.ARW", "DSC1.jpg", "DSC1.png"]);
        let (arw, jpg, png) = (
            Path::new("DSC1.ARW"),
            Path::new("DSC1.jpg"),
            Path::new("DSC1.png"),
        );
        let mut state = ViewerState::open(&listing, arw, true).unwrap();
        // Three photos in two rows of two: cells of 500 by 300.
        state.resize(1002.0, 602.0, 1.0);
        assert_eq!(state.cells().len(), 3);
        state.set_dimensions(arw, 6000, 4000);
        state.set_dimensions(jpg, 3000, 2000);
        state.set_dimensions(png, 2000, 2000);

        // The ARW is fitted to its cell, and the JPEG, half its size, fills the same rectangle.
        let lead = state.bounds().unwrap();
        assert_eq!(state.bounds_of(arw), Some(lead));
        close(lead.width, 450.0);
        close(lead.height, 300.0);
        let half = state.bounds_of(jpg).unwrap();
        for (got, expected) in [
            (half.left, lead.left),
            (half.top, lead.top),
            (half.width, lead.width),
            (half.height, lead.height),
        ] {
            close(got, expected);
        }
        // A square one is as high, in the middle.
        let square = state.bounds_of(png).unwrap();
        close(square.height, 300.0);
        close(square.width, 300.0);
        close(
            square.left + square.width / 2.0,
            lead.left + lead.width / 2.0,
        );

        // Each is asked for at the size it's drawn.
        assert_eq!(state.picture_size_of(arw), Some(PictureSize::Fitted(450)));
        assert_eq!(state.picture_size_of(jpg), Some(PictureSize::Fitted(450)));
        assert_eq!(state.picture_size_of(png), Some(PictureSize::Fitted(300)));

        // At 100% of the ARW, the JPEG is at 200%: both need their full pictures.
        state.zoom_to(1.0, None);
        assert_eq!(state.picture_size_of(arw), Some(PictureSize::Full(6000)));
        assert_eq!(state.picture_size_of(jpg), Some(PictureSize::Full(3000)));
        assert_eq!(state.drawn_side_of(jpg), Some(3000));
        let doubled = state.bounds_of(jpg).unwrap();
        close(doubled.width, 6000.0);
        // At 25%, the JPEG is drawn 1500 pixels long, from its full picture.
        state.zoom_to(0.25, None);
        assert_eq!(state.picture_size_of(jpg), Some(PictureSize::Full(3000)));
        assert_eq!(state.drawn_side_of(jpg), Some(1500));
        assert_eq!(state.drawn_side_of(png), Some(1000));
    }

    #[test]
    fn photos_made_ahead_are_fitted_to_a_cell_of_their_shot() {
        let mut state = viewing(6000, 4000, 1.0);
        state.resize(1002.0, 602.0, 1.0);

        // Alone, the whole pane; with another photo, half of it.
        assert_eq!(state.fit_side((6000, 4000), 1), Some(903));
        assert_eq!(state.fit_side((6000, 4000), 2), Some(500));
        assert_eq!(state.fit_side((6000, 4000), 3), Some(450));
    }

    #[test]
    fn when_the_photo_open_has_no_size_the_others_follow_the_next_one() {
        let listing = entries(&["DSC1.ARW", "DSC1.HIF"]);
        let (arw, hif) = (Path::new("DSC1.ARW"), Path::new("DSC1.HIF"));
        let mut state = ViewerState::open(&listing, arw, true).unwrap();
        state.resize(1000.0, 600.0, 1.0);
        state.set_dimensions(hif, 6000, 4000);

        // Until the ARW's size is read, nothing is placed.
        assert_eq!(state.dimensions(), None);
        assert!(state.bounds_of(hif).is_none());

        state.set_unreadable(arw);
        assert_eq!(state.dimensions(), Some((6000, 4000)));
        assert_eq!(state.bounds_of(hif), state.bounds());
        assert!(state.bounds_of(arw).is_none());
        assert!(state.can_zoom_in());
        // It's still the photo open.
        assert_eq!(state.path(), arw);
        // A size that's known stays.
        state.set_unreadable(hif);
        assert_eq!(state.size_of(hif), Some((6000, 4000)));
    }

    #[test]
    fn a_photo_gone_from_its_name_gives_way_to_another_of_it() {
        let listing = entries(&["DSC1.ARW", "DSC1.HIF", "DSC2.ARW"]);
        let (arw, hif) = (Path::new("DSC1.ARW"), Path::new("DSC1.HIF"));
        let mut state = ViewerState::open(&listing, arw, true).unwrap();
        state.resize(1000.0, 600.0, 1.0);
        state.set_dimensions(arw, 6000, 4000);
        state.set_dimensions(hif, 3000, 2000);
        state.zoom_to(1.0, None);

        // A JPEG made of it joins it, and the zoom stays.
        state.update_entries(&entries(&["DSC1.ARW", "DSC1.HIF", "DSC1.jpg", "DSC2.ARW"]));
        assert_eq!(state.shot(), paths(&["DSC1.ARW", "DSC1.HIF", "DSC1.jpg"]));
        assert_eq!(state.cells().len(), 3);
        assert_eq!(state.zoom(), Zoom::Scale(1.0));
        assert_eq!(state.position(), Some((1, 2)));

        // Without the ARW, the HIF is the photo open, fitted, and keeps its size.
        state.update_entries(&entries(&["DSC1.HIF", "DSC1.jpg", "DSC2.ARW"]));
        assert_eq!(state.path(), hif);
        assert_eq!(state.shot(), paths(&["DSC1.HIF", "DSC1.jpg"]));
        assert_eq!(state.zoom(), Zoom::Fit);
        assert_eq!(state.dimensions(), Some((3000, 2000)));

        // Without any of them, the photo is gone, and stepping goes on from its place.
        state.update_entries(&entries(&["DSC2.ARW"]));
        assert_eq!(state.position(), None);
        assert!(state.shot().is_empty());
        assert!(state.cells().is_empty());
        assert_eq!(state.destination(Step::Next), Some(Path::new("DSC2.ARW")));
        state.set_dimensions(hif, 3000, 2000);
        assert_eq!(state.dimensions(), None);
    }

    #[test]
    fn stepping_by_shot_shows_the_format_open_alone_and_steps_from_name_to_name() {
        let listing = entries(&[
            "Selects", "DSC1.ARW", "DSC1.HIF", "DSC2.ARW", "dsc2.jpg", "DSC3.HIF", "DSC4.ARW",
            "DSC4.HIF",
        ]);
        let (arw, hif) = (Path::new("DSC1.ARW"), Path::new("DSC1.HIF"));
        let mut state = ViewerState::open(&listing, hif, false).unwrap();
        state.set_by_shot(true);
        state.resize(1000.0, 600.0, 1.0);
        assert!(state.is_by_shot() && state.steps_by_shot());

        // The HIF shows alone, in the whole pane, and the place counts names.
        assert_eq!(state.shot(), paths(&["DSC1.HIF"]));
        assert_eq!(state.cells().len(), 1);
        assert_eq!(state.position(), Some((1, 4)));
        // What's done to the photos shown takes every format of the name.
        assert_eq!(state.whole_shot(), paths(&["DSC1.ARW", "DSC1.HIF"]));
        // A size read for the ARW, which isn't shown, doesn't count.
        state.set_dimensions(arw, 6192, 4128);
        assert_eq!(state.size_of(arw), None);

        // Each step opens the next name's HIF alone, or a name without one, its first photo.
        assert_eq!(state.destination(Step::Next), Some(Path::new("DSC2.ARW")));
        assert_eq!(state.destination_shot(Step::Next), paths(&["DSC2.ARW"]));
        assert!(state.step(Step::Next));
        assert_eq!(state.shot(), paths(&["DSC2.ARW"]));
        assert_eq!(state.whole_shot(), paths(&["DSC2.ARW", "dsc2.jpg"]));
        assert_eq!(state.position(), Some((2, 4)));
        assert!(state.step(Step::Next));
        assert_eq!(state.path(), Path::new("DSC3.HIF"));
        assert_eq!(state.destination(Step::Next), Some(Path::new("DSC4.HIF")));
        assert!(state.step(Step::Last));
        assert_eq!(state.path(), Path::new("DSC4.HIF"));
        assert!(state.step(Step::First));
        assert_eq!(state.path(), hif);

        // Photo by photo again, the photo stays as it was, and the place counts photos.
        state.set_dimensions(hif, 6192, 4128);
        state.zoom_to(1.0, None);
        state.set_by_shot(false);
        assert!(!state.steps_by_shot());
        assert_eq!(state.zoom(), Zoom::Scale(1.0));
        assert_eq!(state.size_of(hif), Some((6192, 4128)));
        assert_eq!(state.position(), Some((2, 7)));
        assert_eq!(state.whole_shot(), paths(&["DSC1.HIF"]));

        // A step to an ARW photo by photo has the steps by shot open ARWs, where a name has one.
        assert!(state.step(Step::Next));
        assert_eq!(state.path(), Path::new("DSC2.ARW"));
        state.set_by_shot(true);
        assert_eq!(state.path(), Path::new("DSC2.ARW"));
        assert_eq!(state.position(), Some((2, 4)));
        assert!(state.step(Step::Next));
        assert_eq!(state.path(), Path::new("DSC3.HIF"));
        assert!(state.step(Step::Next));
        assert_eq!(state.path(), Path::new("DSC4.ARW"));
    }

    #[test]
    fn stepping_by_shot_a_photo_gone_gives_way_to_another_of_its_name() {
        let listing = entries(&["DSC1.ARW", "DSC1.HIF", "DSC2.ARW", "DSC2.HIF"]);
        let (arw, hif) = (Path::new("DSC1.ARW"), Path::new("DSC1.HIF"));
        let mut state = ViewerState::open(&listing, hif, false).unwrap();
        state.set_by_shot(true);
        state.resize(1000.0, 600.0, 1.0);
        state.set_dimensions(hif, 6192, 4128);
        state.zoom_to(1.0, None);

        // Without the HIF, the ARW shows in its place, fitted, its size still to be read.
        state.update_entries(&entries(&["DSC1.ARW", "DSC2.ARW", "DSC2.HIF"]));
        assert_eq!(state.path(), arw);
        assert_eq!(state.shot(), paths(&["DSC1.ARW"]));
        assert_eq!(state.position(), Some((1, 2)));
        assert_eq!(state.zoom(), Zoom::Fit);
        assert_eq!(state.dimensions(), None);
        // The next name still opens on its HIF.
        assert_eq!(state.destination(Step::Next), Some(Path::new("DSC2.HIF")));

        // Without any photo of the name, it's gone, and stepping goes on from its place.
        state.update_entries(&entries(&["DSC2.ARW", "DSC2.HIF"]));
        assert_eq!(state.position(), None);
        assert!(state.shot().is_empty());
        assert!(state.whole_shot().is_empty());
        assert_eq!(state.destination(Step::Previous), None);
        assert_eq!(state.destination(Step::Next), Some(Path::new("DSC2.HIF")));
    }

    #[test]
    fn the_format_made_open_side_by_side_is_the_one_steps_open() {
        let listing = entries(&["DSC1.ARW", "DSC1.HIF", "DSC2.ARW", "DSC2.HIF"]);
        let mut state = ViewerState::open(&listing, Path::new("DSC1.ARW"), true).unwrap();
        assert_eq!(state.destination(Step::Next), Some(Path::new("DSC2.ARW")));
        assert!(state.open_shown(Path::new("DSC1.HIF")));
        assert_eq!(state.destination(Step::Next), Some(Path::new("DSC2.HIF")));

        // Alone, stepping by shot, the HIFs stay open.
        state.set_by_shot(true);
        state.set_side_by_side(false);
        assert_eq!(state.shot(), paths(&["DSC1.HIF"]));
        assert_eq!(state.position(), Some((1, 2)));
        assert!(state.step(Step::Next));
        assert_eq!(state.path(), Path::new("DSC2.HIF"));

        // Side by side shows the whole shot, and once it's off again, stepping is still by shot.
        state.set_side_by_side(true);
        assert_eq!(state.shot(), paths(&["DSC2.ARW", "DSC2.HIF"]));
        state.set_side_by_side(false);
        assert_eq!(state.shot(), paths(&["DSC2.HIF"]));
        assert_eq!(state.position(), Some((2, 2)));
    }

    #[test]
    fn switching_how_it_steps_after_the_photo_went_keeps_its_place() {
        let listing = entries(&["A.ARW", "A.HIF", "B.jpg", "C.jpg"]);
        let mut state = ViewerState::open(&listing, Path::new("B.jpg"), false).unwrap();
        state.update_entries(&entries(&["A.ARW", "A.HIF", "C.jpg"]));
        assert_eq!(state.position(), None);
        assert_eq!(state.destination(Step::Next), Some(Path::new("C.jpg")));

        // By shot, its place is still between A's photos and C.
        state.set_by_shot(true);
        assert_eq!(state.destination(Step::Next), Some(Path::new("C.jpg")));
        assert_eq!(state.destination(Step::Previous), Some(Path::new("A.ARW")));
        // So it is photo by photo again, and side by side.
        state.set_by_shot(false);
        assert_eq!(state.destination(Step::Next), Some(Path::new("C.jpg")));
        assert_eq!(state.destination(Step::Previous), Some(Path::new("A.HIF")));
        state.set_side_by_side(true);
        assert_eq!(state.destination(Step::Next), Some(Path::new("C.jpg")));
        assert_eq!(state.destination(Step::Previous), Some(Path::new("A.ARW")));

        // Past the last photo, it stays past it.
        let mut state = ViewerState::open(&listing, Path::new("C.jpg"), false).unwrap();
        state.update_entries(&entries(&["A.ARW", "A.HIF", "B.jpg"]));
        state.set_by_shot(true);
        assert_eq!(state.destination(Step::Next), None);
        assert_eq!(state.destination(Step::Previous), Some(Path::new("B.jpg")));
    }

    #[test]
    fn a_photo_held_isnt_replaced_by_another_of_its_name() {
        let listing = entries(&["DSC1.ARW", "DSC1.HIF", "DSC2.ARW"]);
        let (arw, hif) = (Path::new("DSC1.ARW"), Path::new("DSC1.HIF"));
        let mut state = ViewerState::open(&listing, hif, false).unwrap();
        state.set_by_shot(true);
        state.hold(true);

        // Gone, it stays the photo open, as an edit of it alone is of it.
        state.update_entries(&entries(&["DSC1.ARW", "DSC2.ARW"]));
        assert_eq!(state.path(), hif);
        assert_eq!(state.position(), None);
        assert!(state.shot().is_empty());
        // Next goes to what took its place in the folder.
        assert_eq!(state.destination(Step::Next), Some(arw));

        // Back, it's open again; let go, another of its name takes its place once it's gone.
        state.update_entries(&listing);
        assert_eq!(state.position(), Some((1, 2)));
        state.hold(false);
        state.update_entries(&entries(&["DSC1.ARW", "DSC2.ARW"]));
        assert_eq!(state.path(), arw);
    }

    #[test]
    fn a_format_kept_is_what_steps_open_whatever_the_photo_open() {
        let listing = entries(&["DSC1.ARW", "DSC2.ARW", "DSC2.HIF"]);
        let mut state = ViewerState::open(&listing, Path::new("DSC1.ARW"), false).unwrap();
        state.set_by_shot(true);
        let arw = KeptFormat {
            format: ImageFormat::Arw,
            extension: "ARW".to_owned(),
        };
        assert_eq!(state.kept_format(), Some(&arw));
        assert_eq!(state.destination(Step::Next), Some(Path::new("DSC2.ARW")));

        state.keep_format(KeptFormat::of(Path::new("DSC9.HIF")).unwrap());
        assert_eq!(state.path(), Path::new("DSC1.ARW"));
        assert_eq!(state.destination(Step::Next), Some(Path::new("DSC2.HIF")));
    }

    #[test]
    fn a_format_is_named_by_the_extension_it_was_kept_from() {
        let hif = KeptFormat::of(Path::new("dsc00001.hif")).unwrap();
        assert_eq!(hif.format, ImageFormat::Heif);
        assert_eq!(hif.extension, "HIF");
        assert_eq!(
            KeptFormat::of(Path::new("export.Jpeg")).unwrap().extension,
            "JPEG"
        );
        assert_eq!(KeptFormat::of(Path::new("notes.txt")), None);
    }

    #[test]
    fn steps_photo_by_photo_by_shot_or_side_by_side() {
        let listing = entries(&["DSC1.ARW", "DSC1.HIF", "DSC2.ARW"]);
        let hif = Path::new("DSC1.HIF");
        let mut state = ViewerState::open(&listing, hif, false).unwrap();
        assert_eq!(state.stepping(), Stepping::Photo);
        assert_eq!(state.position(), Some((2, 3)));

        state.set_stepping(Stepping::Shot);
        assert_eq!(state.stepping(), Stepping::Shot);
        assert!(state.is_by_shot() && !state.is_side_by_side());
        assert_eq!(state.shot(), paths(&["DSC1.HIF"]));
        assert_eq!(state.position(), Some((1, 2)));

        // Side by side keeps how the photo alone stepped, and goes back to it once it's off.
        state.set_stepping(Stepping::SideBySide);
        assert_eq!(state.stepping(), Stepping::SideBySide);
        assert!(state.is_by_shot() && state.is_side_by_side());
        assert_eq!(state.shot(), paths(&["DSC1.ARW", "DSC1.HIF"]));
        state.set_side_by_side(false);
        assert_eq!(state.stepping(), Stepping::Shot);

        // From side by side straight to photo by photo, the photo open staying open.
        state.set_stepping(Stepping::SideBySide);
        state.set_stepping(Stepping::Photo);
        assert!(!state.is_by_shot() && !state.is_side_by_side());
        assert_eq!(state.path(), hif);
        assert_eq!(state.position(), Some((2, 3)));
        state.set_stepping(Stepping::SideBySide);
        state.set_side_by_side(false);
        assert_eq!(state.stepping(), Stepping::Photo);
    }

    #[test]
    fn another_format_of_the_shot_takes_the_place_of_the_photo_open() {
        let listing = entries(&["DSC1.ARW", "DSC1.HIF", "DSC1.JPG", "DSC2.ARW"]);
        let (arw, hif, jpg) = (
            Path::new("DSC1.ARW"),
            Path::new("DSC1.HIF"),
            Path::new("DSC1.JPG"),
        );
        let mut state = ViewerState::open(&listing, arw, false).unwrap();
        // Photo by photo, and side by side, the menu has no say.
        assert!(!state.open_format(hif));
        assert_eq!(state.other_format(true), None);
        assert!(state.other_formats().is_empty());
        state.set_stepping(Stepping::SideBySide);
        assert!(!state.open_format(hif));
        state.set_stepping(Stepping::Shot);
        assert_eq!(state.other_formats(), paths(&["DSC1.HIF", "DSC1.JPG"]));
        assert_eq!(state.other_format(true), Some(hif));
        assert_eq!(state.other_format(false), Some(jpg), "round to the last");
        assert!(!state.open_format(arw), "open already");
        assert!(!state.open_format(Path::new("DSC2.ARW")), "another shot");

        // At Fit, the HIF shows fitted, its size still to be read, and steps open HIFs.
        state.set_dimensions(arw, 6000, 4000);
        state.resize(1000.0, 600.0, 1.0);
        assert!(state.open_format(hif));
        assert_eq!(state.path(), hif);
        assert_eq!(state.shot(), paths(&["DSC1.HIF"]));
        assert_eq!(state.position(), Some((1, 2)));
        assert_eq!(state.dimensions(), None);
        assert_eq!(state.zoom(), Zoom::Fit);
        assert_eq!(state.kept_format(), KeptFormat::of(hif).as_ref());
        assert_eq!(state.other_format(true), Some(jpg));
        assert_eq!(state.other_format(false), Some(arw));
        state.set_dimensions(hif, 6000, 4000);
        assert_eq!(state.zoom(), Zoom::Fit);
    }

    #[test]
    fn a_format_switched_to_zoomed_in_is_drawn_where_the_photo_was() {
        let listing = entries(&["DSC1.ARW", "DSC1.JPG", "DSC1.PNG"]);
        let (arw, jpg, png) = (
            Path::new("DSC1.ARW"),
            Path::new("DSC1.JPG"),
            Path::new("DSC1.PNG"),
        );
        let mut state = ViewerState::open(&listing, arw, false).unwrap();
        state.set_stepping(Stepping::Shot);
        state.set_dimensions(arw, 6000, 4000);
        state.resize(1000.0, 600.0, 2.0);
        state.zoom_to(1.0, None);
        state.pan_by(120.0, -65.0);
        let drawn = state.bounds().unwrap();

        // The JPEG, half the ARW's pixels across and down, waits for its size...
        assert!(state.open_format(jpg));
        assert_eq!(state.zoom(), Zoom::Fit);
        assert_eq!(state.bounds(), None);
        // ...then takes the ARW's place, at 200%, with the same point in the middle.
        state.set_dimensions(jpg, 3000, 2000);
        assert_eq!(state.zoom(), Zoom::Scale(2.0));
        let now = state.bounds().unwrap();
        for (now, drawn) in [
            (now.left, drawn.left),
            (now.top, drawn.top),
            (now.width, drawn.width),
            (now.height, drawn.height),
        ] {
            close(now, drawn);
        }

        // One of another shape fits in that rectangle, in its middle; one that can't be read
        // stays fitted.
        assert!(state.open_format(png));
        state.set_dimensions(png, 4000, 4000);
        let square = state.bounds().unwrap();
        close(square.height, now.height);
        close(square.width, now.height);
        close(square.left + square.width / 2.0, now.left + now.width / 2.0);
        close(square.top + square.height / 2.0, now.top + now.height / 2.0);
        assert!(state.open_format(arw));
        state.set_unreadable(arw);
        assert_eq!(state.zoom(), Zoom::Fit);

        // Stepping by shot, the formats are the shot open's own.
        assert_eq!(state.formats(), state.whole_shot());

        // A step opens the next shot fitted, as always: nothing waits for its size.
        let listing = entries(&["DSC1.ARW", "DSC1.JPG", "DSC2.ARW"]);
        let mut state = ViewerState::open(&listing, arw, false).unwrap();
        state.set_stepping(Stepping::Shot);
        state.set_dimensions(arw, 6000, 4000);
        state.resize(1000.0, 600.0, 1.0);
        state.zoom_to(1.0, None);
        assert!(state.open_format(jpg));
        assert!(state.step(Step::Next));
        state.set_dimensions(Path::new("DSC2.ARW"), 6000, 4000);
        assert_eq!(state.zoom(), Zoom::Fit);
    }

    /// A shot of `names` stepped by shot alone, the first open, 6000 by 4000, in a pane 1000 by
    /// 600 at 100%, dragged off the middle.
    fn zoomed_in_shot(names: &[&str]) -> ViewerState {
        let open = Path::new(names[0]);
        let mut state = ViewerState::open(&entries(names), open, false).unwrap();
        state.set_stepping(Stepping::Shot);
        state.set_dimensions(open, 6000, 4000);
        state.resize(1000.0, 600.0, 1.0);
        state.zoom_to(1.0, None);
        state.pan_by(120.0, -65.0);
        state
    }

    /// Whether two rectangles are the same, as far as floating point goes.
    fn same_bounds(a: ImageBounds, b: ImageBounds) -> bool {
        [
            (a.left, b.left),
            (a.top, b.top),
            (a.width, b.width),
            (a.height, b.height),
        ]
        .iter()
        .all(|(a, b)| (a - b).abs() < 1e-6)
    }

    #[test]
    fn switched_again_before_its_size_is_read_a_format_keeps_where_the_first_was() {
        let (arw, hif) = (Path::new("DSC1.ARW"), Path::new("DSC1.HIF"));
        let mut state = zoomed_in_shot(&["DSC1.ARW", "DSC1.HIF"]);
        let drawn = state.bounds().unwrap();

        // The HIF waits for its size, fitted meanwhile; switched back before it's read, the ARW
        // waits too, for where it was.
        assert!(state.open_format(hif));
        assert!(state.keeps_view());
        assert_eq!(state.zoom(), Zoom::Fit);
        assert!(state.open_format(arw));
        assert!(state.keeps_view());
        state.set_dimensions(arw, 6000, 4000);
        assert!(!state.keeps_view());
        assert_eq!(state.zoom(), Zoom::Scale(1.0));
        assert!(same_bounds(state.bounds().unwrap(), drawn));
    }

    #[test]
    fn switching_between_formats_of_other_shapes_comes_back_where_it_started() {
        let (arw, square) = (Path::new("DSC1.ARW"), Path::new("DSC1.PNG"));
        let mut state = zoomed_in_shot(&["DSC1.ARW", "DSC1.PNG"]);
        let drawn = state.bounds().unwrap();

        // The square fits in the ARW's rectangle, and the ARW comes back as it was, round after
        // round: drawn in the square's rectangle each time, it would shrink by a third.
        for _ in 0..3 {
            assert!(state.open_format(square));
            state.set_dimensions(square, 4000, 4000);
            assert_eq!(state.zoom(), Zoom::Scale(1.0));
            assert!(state.open_format(arw));
            state.set_dimensions(arw, 6000, 4000);
            assert_eq!(state.zoom(), Zoom::Scale(1.0));
            assert!(same_bounds(state.bounds().unwrap(), drawn));
        }

        // Zoomed or dragged since, a switch draws where the photo is now.
        state.zoom_to(2.0, None);
        let now = state.bounds().unwrap();
        assert!(state.open_format(square));
        state.set_dimensions(square, 4000, 4000);
        assert_eq!(state.zoom(), Zoom::Scale(2.0));
        assert!(state.open_format(arw));
        state.set_dimensions(arw, 6000, 4000);
        assert!(same_bounds(state.bounds().unwrap(), now));
    }
}
