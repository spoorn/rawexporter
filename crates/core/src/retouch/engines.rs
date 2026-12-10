//! Which fill a Remove fills with, and the fills, shared by whatever fills a Remove: the screen, a
//! save and a copy. The fill built in is always there; LaMa's model is loaded with the first fill
//! that asks for it, which takes a moment and about 220 MB, and let go of when the app says.
//! Without the model, or with one that won't load, a Remove that asks for LaMa fills with the fill
//! built in, and why is kept for the app to tell.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use super::fill::{Fill, Image, Inpaint, Lama, LamaModel, Level, Mask, PatchMatch, Rect, Region};

/// Which fill a Remove fills with, kept as `built_in` or `lama`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FillEngine {
    /// The content-aware fill built in, [`PatchMatch`]: what a Remove that says none fills with,
    /// as those did before there was a choice.
    #[default]
    BuiltIn,
    /// LaMa, an AI model, [`Lama`].
    Lama,
}

/// The fills Removes are made with, as the module says. Shared between threads.
pub struct Engines {
    lama: Source,
    loaded: Mutex<Loaded>,
    /// Why LaMa last couldn't fill, so the fill built in filled in its place.
    trouble: Arc<Mutex<Option<String>>>,
}

/// Where LaMa's model comes from.
enum Source {
    None,
    File(PathBuf),
    Given(Arc<dyn Inpaint>),
}

/// LaMa's model, as far as it's been loaded.
enum Loaded {
    Not,
    Model(Arc<dyn Inpaint>),
    /// It couldn't be: it isn't tried again until it's let go of.
    Failed,
}

impl Default for Engines {
    /// The fill built in alone.
    fn default() -> Self {
        Self::built_in()
    }
}

impl Engines {
    /// The fill built in alone: a Remove that asks for LaMa fills with it.
    pub fn built_in() -> Self {
        Self::of(Source::None)
    }

    /// The fill built in, and LaMa from the model in the file at `path`, as `just models` puts it
    /// in the repository and the installer beside the app.
    pub fn with_lama_file(path: PathBuf) -> Self {
        Self::of(Source::File(path))
    }

    /// The fill built in, and LaMa from `model`, as a test's.
    pub fn with_lama(model: Arc<dyn Inpaint>) -> Self {
        Self::of(Source::Given(model))
    }

    fn of(lama: Source) -> Self {
        Self {
            lama,
            loaded: Mutex::new(Loaded::Not),
            trouble: Arc::default(),
        }
    }

    /// Whether LaMa has a model to fill with: one given, or its file. Doesn't load it.
    pub fn has_lama(&self) -> bool {
        match &self.lama {
            Source::None => false,
            Source::File(path) => path.is_file(),
            Source::Given(_) => true,
        }
    }

    /// Whether LaMa's model is loaded.
    pub fn is_loaded(&self) -> bool {
        matches!(*self.lock(), Loaded::Model(_))
    }

    /// Why LaMa last couldn't fill, so the fill built in filled in its place: its model couldn't
    /// be loaded, or failed on a hole.
    pub fn trouble(&self) -> Option<String> {
        self.trouble
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Lets go of LaMa's model, as edit mode ends: a fill under way keeps it until it's done, and
    /// the next fill that asks for LaMa loads it again, or tries again to.
    pub fn release(&self) {
        *self.lock() = Loaded::Not;
    }

    /// The fill a Remove that asks for `engine` fills with: the fill built in, or LaMa, whose model
    /// is loaded first if it isn't, in a moment, so call it off the UI thread; without one, the fill
    /// built in. Fills that ask at once wait for one load.
    pub fn fill(&self, engine: FillEngine) -> Filler {
        let lama = match engine {
            FillEngine::BuiltIn => None,
            FillEngine::Lama => self.lama(),
        };
        match lama {
            Some(model) => Filler::Lama(Lama::telling(model, self.trouble.clone())),
            None => Filler::BuiltIn(PatchMatch::default()),
        }
    }

    /// LaMa's model, loaded now if it isn't; none when there's none, or it couldn't be loaded.
    fn lama(&self) -> Option<Arc<dyn Inpaint>> {
        let mut loaded = self.lock();
        match &*loaded {
            Loaded::Model(model) => return Some(model.clone()),
            Loaded::Failed => return None,
            Loaded::Not => {}
        }
        let model: Result<Arc<dyn Inpaint>, String> = match &self.lama {
            Source::None => Err("LaMa's model isn't installed".to_owned()),
            Source::Given(model) => Ok(model.clone()),
            Source::File(path) if !path.is_file() => Err(format!(
                "LaMa's model isn't installed: {} isn't there",
                path.display()
            )),
            Source::File(path) => LamaModel::load(path)
                .map(|model| Arc::new(model) as Arc<dyn Inpaint>)
                .map_err(|error| format!("{error:#}")),
        };
        match model {
            Ok(model) => {
                *loaded = Loaded::Model(model.clone());
                Some(model)
            }
            Err(why) => {
                *loaded = Loaded::Failed;
                *self.trouble.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
                None
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Loaded> {
        self.loaded.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A fill [`Engines`] gives.
pub enum Filler {
    BuiltIn(PatchMatch),
    Lama(Lama),
}

impl Fill for Filler {
    fn window(&self, mask: &Mask, size: (u32, u32), seed: u64) -> Rect {
        match self {
            Self::BuiltIn(fill) => fill.window(mask, size, seed),
            Self::Lama(fill) => fill.window(mask, size, seed),
        }
    }

    fn reads(&self, bounds: Rect, size: (u32, u32), seed: u64) -> Rect {
        match self {
            Self::BuiltIn(fill) => fill.reads(bounds, size, seed),
            Self::Lama(fill) => fill.reads(bounds, size, seed),
        }
    }

    fn fill(
        &self,
        region: &Region,
        seed: u64,
        cancel: &AtomicBool,
        level: &mut dyn FnMut(&Level<'_>),
    ) -> Option<Image> {
        match self {
            Self::BuiltIn(fill) => fill.fill(region, seed, cancel, level),
            Self::Lama(fill) => fill.fill(region, seed, cancel, level),
        }
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Result;

    use super::*;

    /// A model that gives back what it's given, counting how often it was asked.
    #[derive(Default)]
    struct Counting(Mutex<usize>);

    impl Inpaint for Counting {
        fn inpaint(&self, image: Vec<f32>, _: Vec<f32>) -> Result<Vec<f32>> {
            *self.0.lock().unwrap() += 1;
            Ok(image.into_iter().map(|level| level * 255.0).collect())
        }
    }

    #[test]
    fn lama_fills_with_its_model_once_loaded_until_let_go_of() {
        let engines = Engines::with_lama(Arc::new(Counting::default()));
        assert!(engines.has_lama() && !engines.is_loaded());

        assert!(matches!(engines.fill(FillEngine::Lama), Filler::Lama(_)));
        assert!(engines.is_loaded());
        assert!(matches!(
            engines.fill(FillEngine::BuiltIn),
            Filler::BuiltIn(_)
        ));
        engines.release();
        assert!(!engines.is_loaded());
        assert_eq!(engines.trouble(), None);
    }

    #[test]
    fn without_lamas_model_its_removes_take_the_fill_built_in_saying_why() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lama_fp16.onnx");
        let engines = Engines::with_lama_file(path.clone());
        assert!(!engines.has_lama());

        assert!(matches!(engines.fill(FillEngine::Lama), Filler::BuiltIn(_)));
        assert!(engines.trouble().unwrap().contains("isn't installed"));

        // A file that isn't a model fails to load, and isn't tried again until let go of.
        std::fs::write(&path, b"not a model").unwrap();
        assert!(engines.has_lama());
        assert!(matches!(engines.fill(FillEngine::Lama), Filler::BuiltIn(_)));
        engines.release();
        assert!(matches!(engines.fill(FillEngine::Lama), Filler::BuiltIn(_)));
        assert!(
            engines
                .trouble()
                .unwrap()
                .contains("unable to load LaMa's model")
        );
        assert!(matches!(
            Engines::built_in().fill(FillEngine::Lama),
            Filler::BuiltIn(_)
        ));
    }
}
