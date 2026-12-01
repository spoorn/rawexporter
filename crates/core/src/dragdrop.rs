//! Dragging files out of the app's window, and dropping files into it, as Explorer does.
//!
//! A drag out offers the files to whatever they're dropped on, Explorer, the desktop, a chat app
//! or an editor, which decides what to do with them: Explorer moves them on the same drive and
//! copies them to another, as Ctrl and Shift choose. The app never deletes anything for a drag: a
//! program that copies the files and asks the source to remove the originals, as an older one
//! may, is left with them where they were ([`DragEnd::originals_kept`]).
//!
//! What a drop in does is decided by [`verdict`], with Explorer's rules: Ctrl copies, Shift moves,
//! and with neither, files on the drive of the folder they go to move, and others are copied.
//! Alt, or Ctrl with Shift, would make shortcuts, which the app doesn't. A folder can't go into
//! itself, and a move into the folder the files are in already does nothing.
//!
//! On Windows the drag and the drop go through OLE, in the `windows` module. A drag starts from a
//! message of a hidden window of the UI thread's own, outside the app's handlers, since Windows
//! takes the mouse and runs a loop of its own until the drop. The drop target is the app's, in
//! place of GPUI's, which takes every drop as a copy. Elsewhere there's neither.

use std::path::{Path, PathBuf};

use anyhow::Result;
use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};

use crate::fileops::{is_within, same_drive, same_path};

#[cfg(windows)]
mod windows;

/// The effects of a drag as Windows has them, `DROPEFFECT`'s bits: copy, move, and a shortcut.
pub const COPY: u32 = 1;
pub const MOVE: u32 = 2;
pub const LINK: u32 = 4;

/// The longest side of the picture under the pointer while files are dragged out, in pixels.
pub const PICTURE_SIDE: u32 = 120;

/// What a drop does with the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Copy,
    Move,
}

impl Effect {
    /// The effect's bit, as Windows has it.
    pub fn bit(self) -> u32 {
        match self {
            Self::Copy => COPY,
            Self::Move => MOVE,
        }
    }

    /// The verb for what's done, as `Move`.
    pub fn verb(self) -> &'static str {
        match self {
            Self::Copy => "Copy",
            Self::Move => "Move",
        }
    }
}

/// The keys held down during a drag, which choose what a drop does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keys {
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
}

/// What a drop of files into a folder would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The files are moved or copied into the folder.
    Go(Effect),
    /// Nothing happens.
    No(Refusal),
}

/// Why a drop would do nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The keys ask for shortcuts, which aren't made here, or for what the program the files are
    /// dragged from doesn't allow.
    NotOffered,
    /// The folder is one of the folders dragged, or in one.
    IntoItself,
    /// The files are all in the folder already, so a move would leave them where they are.
    AlreadyThere,
    /// Nothing that can be moved or copied is dragged: only whole drives.
    Nothing,
    /// The window takes nothing there, or not now, as while a dialog is open.
    NotHere,
}

impl Verdict {
    pub fn effect(self) -> Option<Effect> {
        match self {
            Self::Go(effect) => Some(effect),
            Self::No(_) => None,
        }
    }

    /// What the pointer says of a drop into the folder called `folder`.
    pub fn description(self, folder: &str) -> Description {
        match self {
            Self::Go(effect) => Description {
                effect: Some(effect),
                message: format!("{} to %1", effect.verb()),
                insert: folder.to_owned(),
            },
            Self::No(Refusal::IntoItself) => Description {
                message: "A folder can't go into itself".to_owned(),
                ..Description::default()
            },
            Self::No(_) => Description::default(),
        }
    }
}

/// What the pointer says over a window as files are dragged there, as Explorer has the drag's
/// picture say it, as `Move to Selects`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Description {
    /// What a drop does; `None` shows that it does nothing.
    pub effect: Option<Effect>,
    /// The words, with `%1` where `insert` goes, which is shown apart, as a folder's name.
    pub message: String,
    pub insert: String,
}

/// What a drop of the files and folders at `items` into the folder `into` does, with `keys` held
/// and the effects the program they come from allows, `allowed`, as [`COPY`], [`MOVE`] and
/// [`LINK`] bits. Explorer's rules decide it from the paths alone, so it's quick enough to ask at
/// every move of the pointer: Ctrl copies, Shift moves, and with neither, a move if every item is
/// on the drive of `into`, or else a copy. A whole drive is never taken.
pub fn verdict(items: &[PathBuf], into: &Path, keys: Keys, allowed: u32) -> Verdict {
    let items: Vec<&PathBuf> = items.iter().filter(|item| !is_drive(item)).collect();
    if items.is_empty() {
        return Verdict::No(Refusal::Nothing);
    }
    if keys.alt || (keys.control && keys.shift) {
        return Verdict::No(Refusal::NotOffered);
    }
    let on_its_drive = items.iter().all(|item| same_drive(item, into));
    let (wanted, other) = if keys.control || (!keys.shift && !on_its_drive) {
        (Effect::Copy, Effect::Move)
    } else {
        (Effect::Move, Effect::Copy)
    };
    let effect = if allowed & wanted.bit() != 0 {
        wanted
    } else if !keys.control && !keys.shift && allowed & other.bit() != 0 {
        other
    } else {
        return Verdict::No(Refusal::NotOffered);
    };
    if items.iter().any(|item| is_within(into, item)) {
        return Verdict::No(Refusal::IntoItself);
    }
    let all_there = items
        .iter()
        .all(|item| item.parent().is_some_and(|parent| same_path(parent, into)));
    if effect == Effect::Move && all_there {
        return Verdict::No(Refusal::AlreadyThere);
    }
    Verdict::Go(effect)
}

/// Whether `path` is a whole drive, as `C:\` or `\\nas\photos`, which has no folder above it.
pub fn is_drive(path: &Path) -> bool {
    path.parent().is_none()
}

/// What the app's window does with files dragged over it, asked by its drop target on the UI
/// thread, outside the app's own handlers.
pub trait DropHandler {
    /// Files are dragged into the window, or over it: what would a drop there do?
    fn over(&self, drag: &Drag<'_>) -> Answer;
    /// The drag left the window, or ended.
    fn leave(&self);
    /// The files were dropped: take them, and say what's done with them.
    fn dropped(&self, drag: &Drag<'_>) -> Answer;
}

/// Files dragged over the app's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drag<'a> {
    pub paths: &'a [PathBuf],
    pub keys: Keys,
    /// The effects the program they come from allows, as [`COPY`], [`MOVE`] and [`LINK`] bits.
    pub allowed: u32,
    /// Where the pointer is, in the window's own pixels from its top left corner.
    pub x: i32,
    pub y: i32,
    /// It's the first the window hears of this drag.
    pub entered: bool,
}

/// What a drop would do, or did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    pub effect: Option<Effect>,
    pub description: Description,
}

impl Answer {
    /// A drop that does nothing.
    pub fn none() -> Self {
        Self::default()
    }
}

/// Files to drag out of the app's window.
#[derive(Debug, Clone)]
pub struct DragRequest {
    /// The files and folders, all in one folder.
    pub paths: Vec<PathBuf>,
    /// The picture under the pointer, as [`drag_picture`] makes it. Without one, Windows shows
    /// one of its own.
    pub picture: Option<RgbaImage>,
    /// The window they're dragged from, by its handle.
    pub window: isize,
}

/// How a drag out ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DragEnd {
    /// The program the files were dropped on copied them and asked for the originals to be
    /// removed, as an older program may. The app never removes them for a drag: they stay.
    pub originals_kept: bool,
}

/// Called once a drag out is over: once the program the files were dropped on is done with
/// them, or with why the drag couldn't start.
pub type Ended = Box<dyn FnOnce(Result<DragEnd, String>) + Send>;

/// Starts dragging the files of `request` out of the window. Call it on the UI thread, while the
/// mouse's button is down: the drag starts with the thread's next message, once what called this
/// has returned, and Windows takes the mouse until they're dropped, Esc is pressed, or the button
/// goes up. `ended` is called on the UI thread once the drag is over, and if the program they
/// were dropped on takes them in the background, as Explorer does, once it's done. Elsewhere
/// than on Windows it fails.
pub fn start_drag(request: DragRequest, ended: Ended) -> Result<()> {
    #[cfg(windows)]
    {
        windows::start(request, ended)
    }
    #[cfg(not(windows))]
    {
        let _ = (request, ended);
        anyhow::bail!("dragging files only works on Windows")
    }
}

/// Puts the app's drop target on its window, the one with the handle `window`, in place of the
/// one there, so `handler` decides what files dropped there do. Call it on the window's thread.
/// It stays until the window goes. Elsewhere than on Windows it fails.
pub fn register_drop_target(window: isize, handler: Box<dyn DropHandler>) -> Result<()> {
    #[cfg(windows)]
    {
        windows::register(window, handler)
    }
    #[cfg(not(windows))]
    {
        let _ = (window, handler);
        anyhow::bail!("dropping files only works on Windows")
    }
}

/// The color of the badge with the number of files dragged: Windows' blue.
const BADGE: Rgba<u8> = Rgba([0, 103, 192, 255]);

/// The badge's height, and the space between its digits and its ends.
const BADGE_HEIGHT: u32 = 22;
const BADGE_PADDING: u32 = 6;

/// The digits' font: 5 by 7 dots each, a row to a byte, its lowest five bits from the left.
const DIGITS: [[u8; 7]; 11] = [
    [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E], // 0
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E], // 1
    [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F], // 2
    [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E], // 3
    [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02], // 4
    [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E], // 5
    [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E], // 6
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08], // 7
    [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E], // 8
    [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C], // 9
    [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00], // +
];

/// How many screen pixels a dot of the font takes each way.
const DOT: u32 = 2;

/// The picture under the pointer while `count` files are dragged out: `thumbnail`, of the one
/// pressed on, shrunk to fit [`PICTURE_SIDE`], with the number of files in a blue badge at its
/// top right corner when there are several. Its pixels are straight, not premultiplied.
pub fn drag_picture(thumbnail: &RgbaImage, count: usize) -> RgbaImage {
    let (width, height) = thumbnail.dimensions();
    let shrink = (f64::from(PICTURE_SIDE) / f64::from(width.max(height).max(1))).min(1.);
    let fitted = |side: u32| ((f64::from(side) * shrink).round() as u32).max(1);
    let photo = imageops::resize(
        thumbnail,
        fitted(width),
        fitted(height),
        FilterType::Triangle,
    );
    if count < 2 {
        return photo;
    }
    let text = if count > 999 {
        "999+".to_owned()
    } else {
        count.to_string()
    };
    let badge = badge(&text);
    // The badge sits on the photo's top right corner, half over it.
    let (above, beside) = (badge.height() / 2, badge.width() / 2);
    let mut picture = RgbaImage::new(photo.width() + beside, photo.height() + above);
    imageops::overlay(&mut picture, &photo, 0, i64::from(above));
    let left = i64::from(photo.width()) - i64::from(beside);
    imageops::overlay(&mut picture, &badge, left.max(0), 0);
    picture
}

/// A blue badge with `text`, white digits or `+`, its ends round.
fn badge(text: &str) -> RgbaImage {
    let glyphs: Vec<&[u8; 7]> = text
        .chars()
        .filter_map(|character| match character {
            '+' => DIGITS.get(10),
            digit => digit
                .to_digit(10)
                .and_then(|digit| DIGITS.get(digit as usize)),
        })
        .collect();
    let glyph_count = glyphs.len() as u32;
    let text_width = (glyph_count * 5 + glyph_count.saturating_sub(1)) * DOT;
    let width = (text_width + 2 * BADGE_PADDING).max(BADGE_HEIGHT);
    let mut badge = RgbaImage::new(width, BADGE_HEIGHT);
    // A rounded bar, its edge smoothed by how much of each pixel it covers.
    let radius = BADGE_HEIGHT as f32 / 2.;
    for (x, y, pixel) in badge.enumerate_pixels_mut() {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let nearest_x = x.clamp(radius, width as f32 - radius);
        let distance = ((x - nearest_x).powi(2) + (y - radius).powi(2)).sqrt();
        let cover = (radius - distance + 0.5).clamp(0., 1.);
        let mut color = BADGE;
        color.0[3] = (cover * 255.).round() as u8;
        *pixel = color;
    }
    let mut left = (width - text_width) / 2;
    let top = (BADGE_HEIGHT - 7 * DOT) / 2;
    for glyph in glyphs {
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..5 {
                if bits & (0x10 >> column) == 0 {
                    continue;
                }
                for dy in 0..DOT {
                    for dx in 0..DOT {
                        let x = left + column * DOT + dx;
                        let y = top + row as u32 * DOT + dy;
                        badge.put_pixel(x, y, Rgba([255, 255, 255, 255]));
                    }
                }
            }
        }
        left += 6 * DOT;
    }
    badge
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(paths: &[&str]) -> Vec<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    const ANY: u32 = COPY | MOVE | LINK;

    fn keys(control: bool, shift: bool, alt: bool) -> Keys {
        Keys {
            control,
            shift,
            alt,
        }
    }

    #[test]
    fn moves_on_the_same_drive_and_copies_to_another_unless_the_keys_say() {
        let here = paths(&["/Photos/a.ARW", "/Photos/Trip"]);
        let into = Path::new("/Sorted");
        let none = Keys::default();

        assert_eq!(verdict(&here, into, none, ANY), Verdict::Go(Effect::Move));
        assert_eq!(
            verdict(&here, into, keys(true, false, false), ANY),
            Verdict::Go(Effect::Copy)
        );
        assert_eq!(
            verdict(&here, into, keys(false, true, false), ANY),
            Verdict::Go(Effect::Move)
        );
        // Shortcuts aren't made.
        for keys in [keys(false, false, true), keys(true, true, false)] {
            assert_eq!(
                verdict(&here, into, keys, ANY),
                Verdict::No(Refusal::NotOffered)
            );
        }
        // Another drive is a path with no drive in common, which only Windows has.
        let elsewhere = paths(&["Photos/a.ARW"]);
        assert_eq!(
            verdict(&elsewhere, into, none, ANY),
            Verdict::Go(Effect::Copy)
        );
        assert_eq!(
            verdict(&elsewhere, into, keys(false, true, false), ANY),
            Verdict::Go(Effect::Move)
        );
    }

    #[cfg(windows)]
    #[test]
    fn copies_from_a_card_to_the_computer() {
        let card = paths(&[r"E:\DCIM\100MSDCF\DSC00001.ARW"]);
        let none = Keys::default();

        assert_eq!(
            verdict(&card, Path::new(r"C:\Photos"), none, ANY),
            Verdict::Go(Effect::Copy)
        );
        assert_eq!(
            verdict(&card, Path::new(r"e:\Selects"), none, ANY),
            Verdict::Go(Effect::Move)
        );
        // One of them on another drive copies them all.
        let mixed = paths(&[r"C:\Photos\a.ARW", r"E:\DCIM\b.ARW"]);
        assert_eq!(
            verdict(&mixed, Path::new(r"C:\Sorted"), none, ANY),
            Verdict::Go(Effect::Copy)
        );
        assert!(is_drive(Path::new(r"C:\")));
        assert!(!is_drive(Path::new(r"C:\Photos")));
    }

    #[test]
    fn takes_only_what_the_source_allows() {
        let here = paths(&["/Photos/a.ARW"]);
        let into = Path::new("/Sorted");

        // A browser's download may only be copied: with no keys, that's what happens.
        assert_eq!(
            verdict(&here, into, Keys::default(), COPY),
            Verdict::Go(Effect::Copy)
        );
        // Shift asks for a move, which isn't allowed.
        assert_eq!(
            verdict(&here, into, keys(false, true, false), COPY),
            Verdict::No(Refusal::NotOffered)
        );
        assert_eq!(
            verdict(&here, into, Keys::default(), LINK),
            Verdict::No(Refusal::NotOffered)
        );
    }

    #[test]
    fn a_folder_never_goes_into_itself_and_a_move_home_does_nothing() {
        let trip = paths(&["/Photos/Trip", "/Photos/a.ARW"]);
        let none = Keys::default();
        let copy = keys(true, false, false);

        for into in ["/Photos/Trip", "/photos/trip/Day 2"] {
            for keys in [none, copy] {
                assert_eq!(
                    verdict(&trip, Path::new(into), keys, ANY),
                    Verdict::No(Refusal::IntoItself),
                    "{into}"
                );
            }
        }
        // Into the folder they're in: a move leaves them there, a copy makes copies.
        let home = Path::new("/Photos");
        assert_eq!(
            verdict(&trip, home, none, ANY),
            Verdict::No(Refusal::AlreadyThere)
        );
        assert_eq!(verdict(&trip, home, copy, ANY), Verdict::Go(Effect::Copy));
        // Some of them from elsewhere: those move.
        let some = paths(&["/Photos/a.ARW", "/Card/b.ARW"]);
        assert_eq!(verdict(&some, home, none, ANY), Verdict::Go(Effect::Move));
        // A whole drive is never taken.
        assert_eq!(
            verdict(&paths(&["/"]), home, none, ANY),
            Verdict::No(Refusal::Nothing)
        );
    }

    #[test]
    fn says_what_a_drop_does() {
        assert_eq!(
            Verdict::Go(Effect::Move).description("Selects"),
            Description {
                effect: Some(Effect::Move),
                message: "Move to %1".to_owned(),
                insert: "Selects".to_owned(),
            }
        );
        assert_eq!(
            Verdict::Go(Effect::Copy).description("Photos").message,
            "Copy to %1"
        );
        let itself = Verdict::No(Refusal::IntoItself).description("Trip");
        assert_eq!(itself.effect, None);
        assert_eq!(itself.message, "A folder can't go into itself");
        assert_eq!(
            Verdict::No(Refusal::AlreadyThere).description("Photos"),
            Description::default()
        );
    }

    #[test]
    fn the_picture_is_the_thumbnail_shrunk_with_a_badge_for_several() {
        let thumbnail = RgbaImage::from_pixel(256, 171, Rgba([200, 60, 30, 255]));

        let one = drag_picture(&thumbnail, 1);
        assert_eq!(one.dimensions(), (120, 80));

        let several = drag_picture(&thumbnail, 12);
        // Two digits are 22 dots wide with their gap, 6 more each side: 34 by 22.
        assert_eq!(several.dimensions(), (120 + 17, 80 + 11));
        // The photo's bottom left, and the badge's middle, which is blue or a digit's white.
        assert_eq!(*several.get_pixel(0, 90), Rgba([200, 60, 30, 255]));
        let middle = *several.get_pixel(120, 11);
        assert!(
            middle == BADGE || middle == Rgba([255, 255, 255, 255]),
            "{middle:?}"
        );
        // Above the photo, beside the badge, there's nothing.
        assert_eq!(several.get_pixel(0, 0).0[3], 0);

        // A small thumbnail isn't enlarged.
        let small = RgbaImage::from_pixel(40, 30, Rgba([0, 0, 0, 255]));
        assert_eq!(drag_picture(&small, 1).dimensions(), (40, 30));
        assert_eq!(badge("999+").width(), (4 * 5 + 3) * DOT + 2 * BADGE_PADDING);
    }
}
