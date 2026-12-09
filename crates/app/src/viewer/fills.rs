//! The fills of an edit's Removes, made in the background for the photos shown while editing. A
//! Remove's fill takes a second or more at the full size, so each is made once, as a patch kept in
//! the [`Patches`] the viewer shares with Save and Copy, and the screen shows it once it's made.
//! A fill tells of the size the screen shows first, as it's filled on the way, then of the full
//! size's. The viewer makes one at a time for each photo, the newest Remove first, and a fill no
//! longer wanted stops: its Remove gone or changed, the photo no longer shown, or edit mode left.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::Task;
use imangoe_core::retouch::{self, Engines, Kind, PatchKey, Patches, PhotoKey, Retouch};
use imangoe_core::thumbnail::full_picture;

/// A fill under way, of the Remove numbered `retouch` of the photo at `photo`, as the retouches
/// up to it that reach it make the photo (`made`, from [`retouch::chain`]). Dropped, it's
/// cancelled.
pub struct Fill {
    pub photo: PathBuf,
    pub retouch: u64,
    pub made: u64,
    /// A patch of it has landed, which the screen shows: its area waits no longer.
    pub shown: bool,
    cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Fill {
    /// The fill of the Remove numbered `retouch`, `made` as [`retouch::chain`] says, of the photo
    /// at `photo`, which `task` makes, stopping once `cancel` is set.
    pub fn new(
        photo: PathBuf,
        retouch: u64,
        made: u64,
        cancel: Arc<AtomicBool>,
        task: Task<()>,
    ) -> Self {
        Self {
            photo,
            retouch,
            made,
            shown: false,
            cancel,
            _task: task,
        }
    }

    /// Whether it's of the photo at `path` and fills what `retouch` and `made` say.
    pub fn fills(&self, path: &Path, retouch: u64, made: u64) -> bool {
        self.photo == path && self.retouch == retouch && self.made == made
    }
}

impl Drop for Fill {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// How a fill ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Its patch is kept at the full size.
    Filled,
    /// It was cancelled.
    Cancelled,
    /// There's nothing to fill: its area covers none of the photo.
    Nothing,
    /// The photo couldn't be read, for this reason.
    Failed(String),
}

/// Which of `retouches` to fill next: the newest Remove `wanted` says needs a fill, by what it and
/// the retouches before it make of the photo, `made` as [`retouch::chain`] gives it.
pub fn next_to_fill(
    retouches: &[Retouch],
    made: &[u64],
    wanted: impl Fn(u64) -> bool,
) -> Option<usize> {
    retouches
        .iter()
        .zip(made)
        .enumerate()
        .rev()
        .find(|(_, (retouch, made))| matches!(retouch.kind, Kind::Remove { .. }) && wanted(**made))
        .map(|(at, _)| at)
}

/// How many times a photo `full` pixels long can be halved and still be as sharp as a picture
/// `shown` pixels long: the size of a fill the screen can show first. 0 when only the full size
/// is as sharp.
pub fn shown_halvings(full: u32, shown: u32) -> u32 {
    let mut halvings = 0;
    while halvings < 16 && full >> (halvings + 1) >= shown.max(1) {
        halvings += 1;
    }
    halvings
}

/// What to fill: the Remove at `at` of `retouches` of the photo at `path`, which `photo` says the
/// file of and `full` the full size of, upright, and the size the screen shows first, `shown`
/// halvings from the full size, or 0 for the full size alone.
pub struct Request {
    pub path: PathBuf,
    pub photo: PhotoKey,
    pub full: (u32, u32),
    pub retouches: Vec<Retouch>,
    pub at: usize,
    pub shown: u32,
}

/// Fills what `request` asks for as a JPEG saved of the edit has it filled: reads the photo's full
/// picture, makes the retouches before the Remove, their Removes' patches as `patches` keeps them
/// or filled now, then fills its hole with the fill `engines` gives for it, keeping its patch in
/// `patches`. On the way, the size the screen shows first is kept too, if the fill fills one, as
/// the fill built in does and LaMa doesn't. `landed` is told of each patch kept. Stops once
/// `cancel` is set. Reads and fills the whole photo, a second or more, so call it off the UI
/// thread.
pub fn fill(
    request: &Request,
    patches: &Patches,
    engines: &Engines,
    cancel: &AtomicBool,
    landed: &mut dyn FnMut(),
) -> Outcome {
    let Request {
        path,
        photo,
        full,
        retouches,
        at,
        shown,
    } = request;
    let (at, shown) = (*at, *shown);
    let cancelled = || cancel.load(Ordering::Relaxed);
    let made = retouch::chain(&retouches[..retouches.len().min(at + 1)], *full);
    let (Some(remove), Some(&made)) = (retouches.get(at), made.get(at)) else {
        return Outcome::Nothing;
    };
    let Kind::Remove { seed, engine } = remove.kind else {
        return Outcome::Nothing;
    };
    let key = PatchKey {
        photo: photo.clone(),
        made,
    };
    if cancelled() {
        return Outcome::Cancelled;
    }
    // A save may have filled it since the fill was asked for.
    if patches.full(&key).is_some() {
        landed();
        return Outcome::Filled;
    }
    let mut picture = match full_picture(path) {
        Ok(full) => full.pixels,
        Err(error) => return Outcome::Failed(format!("{error:#}")),
    };
    let before = &retouches[..at];
    if !retouch::apply_until_cancelled(&mut picture, before, Some(patches), engines, photo, cancel)
    {
        return Outcome::Cancelled;
    }
    if patches.full(&key).is_some() {
        landed();
        return Outcome::Filled;
    }
    let mut first = shown > 0;
    let filled = retouch::removed(
        &picture,
        &remove.area,
        seed,
        &engines.fill(engine),
        cancel,
        &mut |on_way| {
            let halvings = on_way.halvings();
            if first && halvings > 0 && halvings <= shown {
                first = false;
                patches.keep(key.clone(), on_way.patch());
                landed();
            }
        },
    );
    match filled {
        Some(patch) => {
            patches.keep(key, patch);
            landed();
            Outcome::Filled
        }
        None if cancelled() => Outcome::Cancelled,
        None => Outcome::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use image::{Rgba, RgbaImage};
    use imangoe_core::retouch::fill::Inpaint;
    use imangoe_core::retouch::{Area, FillEngine};

    use super::*;

    fn square(left: f32, top: f32, right: f32, bottom: f32) -> Area {
        Area::lasso([[left, top], [right, top], [right, bottom], [left, bottom]])
    }

    fn retouch(id: u64, kind: Kind) -> Retouch {
        Retouch {
            id,
            kind,
            area: square(0.3, 0.3, 0.7, 0.7),
        }
    }

    #[test]
    fn the_newest_remove_without_its_fill_comes_first() {
        let retouches = [
            retouch(
                1,
                Kind::Remove {
                    seed: 1,
                    engine: FillEngine::BuiltIn,
                },
            ),
            retouch(2, Kind::Blur { amount: 50.0 }),
            retouch(
                3,
                Kind::Remove {
                    seed: 3,
                    engine: FillEngine::BuiltIn,
                },
            ),
            retouch(4, Kind::Pixelate { size: 10.0 }),
        ];
        let made = retouch::chain(&retouches, (600, 400));

        assert_eq!(next_to_fill(&retouches, &made, |_| true), Some(2));
        let filled = made[2];
        assert_eq!(
            next_to_fill(&retouches, &made, |made| made != filled),
            Some(0)
        );
        assert_eq!(next_to_fill(&retouches, &made, |_| false), None);
        assert_eq!(next_to_fill(&retouches[1..2], &made[1..2], |_| true), None);
    }

    #[test]
    fn the_screen_shows_first_the_coarsest_size_as_sharp_as_it() {
        assert_eq!(shown_halvings(6192, 2560), 1);
        assert_eq!(shown_halvings(6192, 1616), 1);
        assert_eq!(shown_halvings(6192, 1500), 2);
        assert_eq!(shown_halvings(300, 300), 0);
        assert_eq!(shown_halvings(300, 1000), 0);
    }

    /// Saves a grey PNG `width` by `height` with a red square in its middle third.
    fn grey_with_red(path: &Path, width: u32, height: u32) {
        RgbaImage::from_fn(width, height, |x, y| {
            let inside = (width / 3..2 * width / 3).contains(&x)
                && (height / 3..2 * height / 3).contains(&y);
            if inside {
                Rgba([220, 30, 30, 255])
            } else {
                Rgba([128, 128, 128, 255])
            }
        })
        .save(path)
        .unwrap();
    }

    #[test]
    fn fills_a_remove_keeping_its_patch_and_the_size_the_screen_shows_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        grey_with_red(&path, 600, 400);
        let photo = PhotoKey::of(&path).unwrap();
        let mut request = Request {
            path,
            photo: photo.clone(),
            full: (600, 400),
            retouches: vec![
                retouch(1, Kind::Blur { amount: 10.0 }),
                retouch(
                    2,
                    Kind::Remove {
                        seed: 4,
                        engine: FillEngine::BuiltIn,
                    },
                ),
            ],
            at: 1,
            shown: 1,
        };
        let patches = Patches::default();
        let mut landings = 0;

        let outcome = fill(
            &request,
            &patches,
            &Engines::default(),
            &AtomicBool::new(false),
            &mut || {
                landings += 1;
            },
        );

        assert_eq!(outcome, Outcome::Filled);
        assert_eq!(landings, 2, "halved once on the way, then at the full size");
        let key = PatchKey {
            photo,
            made: retouch::chain(&request.retouches, request.full)[1],
        };
        let patch = patches.full(&key).expect("the full size's patch");
        assert_eq!(patch.photo, (600, 400));
        // Asked again, it's there already.
        let mut again = 0;
        request.shown = 0;
        let outcome = fill(
            &request,
            &patches,
            &Engines::default(),
            &AtomicBool::new(false),
            &mut || {
                again += 1;
            },
        );
        assert_eq!(outcome, Outcome::Filled);
        assert_eq!(again, 1);
    }

    /// A model that gives back what it's given, the hole black.
    struct Black;

    impl Inpaint for Black {
        fn inpaint(&self, image: Vec<f32>, _: Vec<f32>) -> anyhow::Result<Vec<f32>> {
            Ok(image.into_iter().map(|level| level * 255.0).collect())
        }
    }

    #[test]
    fn a_remove_by_lama_lands_whole_with_no_size_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        grey_with_red(&path, 600, 400);
        let photo = PhotoKey::of(&path).unwrap();
        let remove = Kind::Remove {
            seed: 1,
            engine: FillEngine::Lama,
        };
        let request = Request {
            path,
            photo: photo.clone(),
            full: (600, 400),
            retouches: vec![retouch(1, remove)],
            at: 0,
            shown: 1,
        };
        let patches = Patches::default();
        let engines = Engines::with_lama(Arc::new(Black));
        let mut landings = 0;

        let outcome = fill(
            &request,
            &patches,
            &engines,
            &AtomicBool::new(false),
            &mut || {
                landings += 1;
            },
        );

        assert_eq!(outcome, Outcome::Filled);
        assert_eq!(landings, 1, "the full size alone");
        let key = PatchKey {
            photo,
            made: retouch::chain(&request.retouches, request.full)[0],
        };
        assert_eq!(patches.full(&key).unwrap().halvings, 0);
        assert!(engines.is_loaded());
    }

    #[test]
    fn a_fill_cancelled_or_of_a_photo_gone_keeps_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        grey_with_red(&path, 300, 200);
        let request = Request {
            path: path.clone(),
            photo: PhotoKey::of(&path).unwrap(),
            full: (300, 200),
            retouches: vec![retouch(
                1,
                Kind::Remove {
                    seed: 1,
                    engine: FillEngine::BuiltIn,
                },
            )],
            at: 0,
            shown: 0,
        };
        let patches = Patches::default();
        let mut landings = 0;

        let cancelled = fill(
            &request,
            &patches,
            &Engines::default(),
            &AtomicBool::new(true),
            &mut || {
                landings += 1;
            },
        );
        assert_eq!(cancelled, Outcome::Cancelled);

        fs::remove_file(&path).unwrap();
        let gone = fill(
            &request,
            &patches,
            &Engines::default(),
            &AtomicBool::new(false),
            &mut || {
                landings += 1;
            },
        );
        assert!(matches!(gone, Outcome::Failed(_)), "{gone:?}");
        assert_eq!(landings, 0);
        assert_eq!(patches.bytes(), 0);
    }
}
