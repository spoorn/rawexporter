//! The open photo and how it fits in the viewer. Input positions, drag distances and drawing
//! bounds are in logical pixels relative to the picture pane. Zoom is in physical screen
//! pixels per original photo pixel, so 100% stays 1:1 at any Windows display scale.

use std::path::{Path, PathBuf};

use imangoe_core::browse::Entry;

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
/// The lines Windows scrolls for a notch of the wheel, unless the user changed it.
const LINES_PER_NOTCH: f64 = 3.0;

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

/// The whole picture's rectangle, before clipping to the pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageBounds {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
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
}

impl Viewport {
    fn fit(self, (width, height): (u32, u32)) -> f64 {
        let logical_scale = (self.width / f64::from(width)).min(self.height / f64::from(height));
        (logical_scale * self.display_scale).min(1.0)
    }
}

#[derive(Debug)]
pub struct ViewerState {
    /// Only the photos, in the order supplied by the browser. Rebuilt on a listing change,
    /// not on every keystroke or frame.
    photos: Vec<PathBuf>,
    path: PathBuf,
    /// The current photo's index, or its former place if the file went away.
    index: usize,
    /// The original, upright size, independent of which preview is displayed.
    dimensions: Option<(u32, u32)>,
    viewport: Option<Viewport>,
    zoom: Zoom,
    /// Displacement of the photo's center from the viewport's center, in original photo
    /// pixels. A resize or DPI change thus keeps the same photo pixel at the center.
    pan: (f64, f64),
}

impl ViewerState {
    /// Opens the selected path only if it is a photo in this listing. Its dimensions and the
    /// viewport can arrive in either order.
    pub fn open(entries: &[Entry], path: &Path) -> Option<Self> {
        let photos = photo_paths(entries);
        let index = photos.iter().position(|photo| photo == path)?;
        Some(Self {
            photos,
            path: path.to_owned(),
            index,
            dimensions: None,
            viewport: None,
            zoom: Zoom::Fit,
            pan: (0.0, 0.0),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn dimensions(&self) -> Option<(u32, u32)> {
        self.dimensions
    }

    /// One-based place and total for the status bar, or `None` if the photo is no longer listed.
    pub fn position(&self) -> Option<(usize, usize)> {
        (self.photos.get(self.index) == Some(&self.path))
            .then(|| (self.index + 1, self.photos.len()))
    }

    /// A refresh or re-sort keeps the current photo by path. If it disappeared, keep its old
    /// place: Next takes the photo that moved into that slot, Previous the one before it.
    pub fn update_entries(&mut self, entries: &[Entry]) {
        self.photos = photo_paths(entries);
        if let Some(index) = self.photos.iter().position(|path| path == &self.path) {
            self.index = index;
        } else {
            self.reset_picture();
        }
    }

    fn target_index(&self, step: Step) -> Option<usize> {
        let slot = self.index.min(self.photos.len());
        let target = match step {
            Step::First => 0,
            Step::Previous => slot.checked_sub(1)?,
            Step::Next => slot + usize::from(self.position().is_some()),
            Step::Last => self.photos.len().checked_sub(1)?,
        };
        let path = self.photos.get(target)?;
        (path != &self.path).then_some(target)
    }

    /// Where a command would go, for its availability and for prefetching.
    pub fn destination(&self, step: Step) -> Option<&Path> {
        self.target_index(step)
            .map(|index| self.photos[index].as_path())
    }

    pub fn step(&mut self, step: Step) -> bool {
        let Some(index) = self.target_index(step) else {
            return false;
        };
        self.index = index;
        self.path.clone_from(&self.photos[index]);
        self.reset_picture();
        true
    }

    fn reset_picture(&mut self) {
        self.dimensions = None;
        self.zoom = Zoom::Fit;
        self.pan = (0.0, 0.0);
    }

    /// Accept an upright source size only for the listed, currently open path.
    pub fn set_dimensions(&mut self, path: &Path, width: u32, height: u32) {
        if path == self.path && self.position().is_some() && width > 0 && height > 0 {
            self.dimensions = Some((width, height));
            self.clamp_pan();
        }
    }

    pub fn resize(&mut self, width: f32, height: f32, display_scale: f32) {
        self.viewport = [width, height, display_scale]
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
            .then_some(Viewport {
                width: f64::from(width),
                height: f64::from(height),
                display_scale: f64::from(display_scale),
            });
        self.clamp_pan();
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

    /// Whether the photo is larger than the pane, so it can be dragged.
    pub fn can_pan(&self) -> bool {
        let (Some(bounds), Some(viewport)) = (self.bounds(), self.viewport) else {
            return false;
        };
        bounds.width > viewport.width + 0.5 || bounds.height > viewport.height + 0.5
    }

    /// Physical pixels per photo pixel, including the magnification computed for Fit.
    pub fn scale(&self) -> Option<f64> {
        let viewport = self.viewport?;
        let dimensions = self.dimensions?;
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
        let (width, height) = self.dimensions?;
        let scale = self.logical_scale()?;
        let (width, height) = (f64::from(width) * scale, f64::from(height) * scale);
        Some(ImageBounds {
            left: (viewport.width - width) / 2.0 + self.pan.0 * scale,
            top: (viewport.height - height) / 2.0 + self.pan.1 * scale,
            width,
            height,
        })
    }

    /// Keep the photo pixel under `anchor` at the same logical point, as far as the edges
    /// allow. A keyboard zoom has no anchor and keeps the pixel at the center. Any scale is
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
        let (Some(viewport), Some(dimensions)) = (self.viewport, self.dimensions) else {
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
            (self.dimensions, self.viewport, self.logical_scale())
        else {
            return;
        };
        // Only the part that overflows an axis can pan. If it fits, that axis stays centered.
        let limit_x = ((f64::from(width) - viewport.width / scale) / 2.0).max(0.0);
        let limit_y = ((f64::from(height) - viewport.height / scale) / 2.0).max(0.0);
        self.pan.0 = self.pan.0.clamp(-limit_x, limit_x);
        self.pan.1 = self.pan.1.clamp(-limit_y, limit_y);
    }

    /// At or below fit, request just the displayed size. Zooming past fit asks for full
    /// detail rather than a fresh decode at every wheel step. Compare whole device pixels:
    /// rounding a Fit scale to the input's precision needn't trigger a full decode.
    pub fn picture_size(&self) -> Option<PictureSize> {
        let dimensions = self.dimensions?;
        let fitted = long_side_at(dimensions, self.viewport?.fit(dimensions));
        let drawn = long_side_at(dimensions, self.scale()?);
        if let Zoom::Scale(scale) = self.zoom
            && (drawn > fitted || scale >= 1.0)
        {
            return Some(PictureSize::Full(
                dimensions.0.max(dimensions.1).min(MAX_TEXTURE_SIDE),
            ));
        }
        Some(PictureSize::Fitted(drawn.min(MAX_TEXTURE_SIDE)))
    }

    /// The screen pixels the photo's longer side takes as drawn, up to its own pixels: what a
    /// picture of it needs to look sharp.
    pub fn drawn_side(&self) -> Option<u32> {
        Some(long_side_at(self.dimensions?, self.scale()?).min(MAX_TEXTURE_SIDE))
    }

    /// The screen pixels the longer side of another photo of `dimensions` would take at Fit in
    /// this pane: what a picture of it made ahead of a step there needs.
    pub fn fit_side(&self, dimensions: (u32, u32)) -> Option<u32> {
        if dimensions.0 == 0 || dimensions.1 == 0 {
            return None;
        }
        let fit = self.viewport?.fit(dimensions);
        Some(long_side_at(dimensions, fit).min(MAX_TEXTURE_SIDE))
    }
}

fn photo_paths(entries: &[Entry]) -> Vec<PathBuf> {
    entries
        .iter()
        .filter(|entry| !entry.is_folder())
        .map(|entry| entry.path.clone())
        .collect()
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
        let mut state = ViewerState::open(&entries(&[PHOTO]), path).unwrap();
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
        assert!(ViewerState::open(&listing, Path::new("Subfolder")).is_none());
        assert!(ViewerState::open(&listing, Path::new("missing.jpg")).is_none());
        assert!(ViewerState::open(&[], Path::new(PHOTO)).is_none());
        let mut state = ViewerState::open(&listing, Path::new("shot.ARW")).unwrap();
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
            assert_eq!(state.fit_side((6192, 4128)), Some(1620));
            assert_eq!(state.fit_side((4128, 6192)), Some(1080));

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
            assert_eq!(state.fit_side((6192, 4128)), Some(1620));
        }
        assert!(PictureSize::Fitted(1000).covered_by(980));
        assert!(!PictureSize::Fitted(1000).covered_by(979));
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
        assert_eq!(state.fit_side((40_000, 20_000)), Some(1200));
    }

    #[test]
    fn waits_for_valid_dimensions_and_layout_in_either_order() {
        let path = Path::new(PHOTO);
        let mut state = ViewerState::open(&entries(&[PHOTO]), path).unwrap();
        state.resize(800.0, 600.0, 1.5);
        state.set_dimensions(path, 0, 300);
        assert!(state.scale().is_none());
        state.set_dimensions(path, 1000, 500);
        state.zoom_by(f32::NAN, None);
        state.set_zoom(Zoom::Scale(0.0), None);
        state.pan_by(f32::INFINITY, 10.0);
        assert_eq!(state.zoom(), Zoom::Fit);
        assert_eq!(state.fit_side((0, 300)), None);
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
}
