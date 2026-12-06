//! The thumbnails in memory: pictures ready to draw, one per file, within a memory budget. When
//! the budget is exceeded, the least recently shown go first and the caller frees their copies on
//! the GPU. Also how a thumbnail becomes such a picture, which runs in the background, through the
//! thumbnails kept on disk.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use gpui_kit::{RenderImage, SharedString};
use image::{Frame, RgbaImage};
use imangoe_core::thumbnail::{
    ThumbnailCache, ThumbnailRequest, swap_red_and_blue, thumbnail_with_tile_threads,
};

/// How much memory the thumbnails may take: 256 MB of decoded pixels. The ones on screen also
/// have a copy on the GPU, which goes when they leave the store.
pub const MEMORY_BUDGET: usize = 256 * 1024 * 1024;

/// How much disk space the thumbnails kept on disk may take: 1 GB, about 60,000 of the usual
/// 256-pixel thumbnails, which take about 17 KB each.
pub const DISK_CACHE_LIMIT: u64 = 1024 * 1024 * 1024;

/// Where thumbnails are kept on disk: `%LOCALAPPDATA%\imangoe\thumbnails`.
pub fn cache_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|dir| dir.join("imangoe").join("thumbnails"))
}

/// What a failed thumbnail counts toward the budget besides its message, so a folder of files
/// that can't be shown can't grow the store without bound.
const FAILURE_COST: usize = 256;

/// A file's size and modified time as listed, to tell whether it has changed since its
/// thumbnail was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileVersion {
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
}

impl FileVersion {
    fn of(request: &ThumbnailRequest) -> Self {
        Self {
            size: request.size,
            modified: request.modified,
        }
    }
}

/// A finished thumbnail: the picture, or why there is none.
pub type Made = Result<Arc<RenderImage>, String>;

/// What the store has to show for a file.
#[derive(Debug, Default)]
pub struct Lookup {
    /// The picture. It can be of an older version of the file, or made at another size, until
    /// the right one is made.
    pub picture: Option<Arc<RenderImage>>,
    /// Why no thumbnail could be made of this version of the file.
    pub failure: Option<SharedString>,
}

pub struct ThumbnailStore {
    budget: usize,
    used: usize,
    /// Counts lookups and insertions, to tell which thumbnails were shown least recently.
    clock: u64,
    slots: HashMap<PathBuf, Slot>,
}

struct Slot {
    version: FileVersion,
    content: Content,
    last_used: u64,
}

enum Content {
    /// A picture, made at most `side` pixels on its longer side.
    Picture {
        image: Arc<RenderImage>,
        side: u32,
    },
    Failed(SharedString),
}

impl Slot {
    /// What the slot counts toward the budget, in bytes.
    fn cost(&self) -> usize {
        match &self.content {
            Content::Picture { image, .. } => picture_bytes(image),
            Content::Failed(message) => message.len() + FAILURE_COST,
        }
    }

    fn into_picture(self) -> Option<Arc<RenderImage>> {
        match self.content {
            Content::Picture { image, .. } => Some(image),
            Content::Failed(_) => None,
        }
    }
}

impl ThumbnailStore {
    /// An empty store that keeps at most `budget` bytes of pictures.
    pub fn new(budget: usize) -> Self {
        Self {
            budget,
            used: 0,
            clock: 0,
            slots: HashMap::new(),
        }
    }

    /// What there is to show for the file at `path`, now at `version`. This counts as showing
    /// it, which keeps it in the store longer.
    pub fn lookup(&mut self, path: &Path, version: FileVersion) -> Lookup {
        let Some(slot) = self.slots.get_mut(path) else {
            return Lookup::default();
        };
        self.clock += 1;
        slot.last_used = self.clock;
        match &slot.content {
            Content::Picture { image, .. } => Lookup {
                picture: Some(image.clone()),
                failure: None,
            },
            Content::Failed(message) if slot.version == version => Lookup {
                picture: None,
                failure: Some(message.clone()),
            },
            // The file has changed since; it gets another try.
            Content::Failed(_) => Lookup::default(),
        }
    }

    /// Whether a thumbnail of the file at `path`, now at `version`, has to be made at `side`:
    /// unless the store has one of this version at that size, or this version can't be shown.
    pub fn needs(&self, path: &Path, version: FileVersion, side: u32) -> bool {
        match self.slots.get(path) {
            Some(slot) if slot.version == version => match &slot.content {
                Content::Picture { side: made_at, .. } => *made_at != side,
                Content::Failed(_) => false,
            },
            _ => true,
        }
    }

    /// Keeps a finished thumbnail in place of any older one of the file, then drops the least
    /// recently shown until the store is within its budget. Returns the pictures that went, for
    /// the caller to free on the GPU.
    pub fn insert(&mut self, request: &ThumbnailRequest, made: Made) -> Vec<Arc<RenderImage>> {
        let content = match made {
            Ok(image) => Content::Picture {
                image,
                side: request.max_side,
            },
            Err(message) => Content::Failed(message.into()),
        };
        self.clock += 1;
        let slot = Slot {
            version: FileVersion::of(request),
            content,
            last_used: self.clock,
        };
        self.used += slot.cost();
        let mut gone = Vec::new();
        if let Some(old) = self.slots.insert(request.path.clone(), slot) {
            self.used -= old.cost();
            gone.extend(old.into_picture());
        }
        while self.used > self.budget {
            // Never the one just added, which is about to be shown.
            let oldest = self
                .slots
                .iter()
                .filter(|(path, _)| **path != request.path)
                .min_by_key(|(_, slot)| slot.last_used)
                .map(|(path, _)| path.clone());
            let Some(slot) = oldest.and_then(|path| self.slots.remove(&path)) else {
                break;
            };
            self.used -= slot.cost();
            gone.extend(slot.into_picture());
        }
        gone
    }

    /// Forgets the files that couldn't be shown, so they get another try, as on a refresh: a
    /// file can fail because another program had it open.
    pub fn forget_failures(&mut self) {
        let mut freed = 0;
        self.slots.retain(|_, slot| {
            let failed = matches!(slot.content, Content::Failed(_));
            if failed {
                freed += slot.cost();
            }
            !failed
        });
        self.used -= freed;
    }

    /// The memory the thumbnails take, in bytes.
    #[cfg(test)]
    pub fn used(&self) -> usize {
        self.used
    }

    /// The picture the store has for the file at `path`, whatever its version or size, as for
    /// the picture under the pointer when it's dragged.
    pub fn picture(&self, path: &Path) -> Option<Arc<RenderImage>> {
        match &self.slots.get(path)?.content {
            Content::Picture { image, .. } => Some(image.clone()),
            Content::Failed(_) => None,
        }
    }

    /// Roughly how many thumbnails of photos made at `side` fit in the budget. Photos are taken
    /// to be 3:2, as the a6700's are.
    pub fn capacity(&self, side: u32) -> usize {
        let side = side as usize;
        self.budget / (side * side * 4 * 2 / 3).max(1)
    }
}

/// The memory a picture's pixels take: four bytes each.
fn picture_bytes(image: &RenderImage) -> usize {
    let size = image.size(0);
    let pixels =
        usize::try_from(size.width.0).unwrap_or(0) * usize::try_from(size.height.0).unwrap_or(0);
    pixels * 4
}

/// Makes the thumbnail a request asks for, as a picture ready to draw: from `cache` when it has
/// one of this version of the file at this size, or else from the file, keeping it in `cache`.
/// This reads files, so it runs in the background. A failure says why, for the tile's tooltip.
pub fn make(request: &ThumbnailRequest, cache: Option<&ThumbnailCache>) -> Made {
    let made = match cache.and_then(|cache| cache.get(request)) {
        Some(kept) => kept,
        None => {
            // Grid workers already decode several files at once. A HEIF without an embedded
            // thumbnail should use just its own worker, even if its main picture has many tiles.
            let made = thumbnail_with_tile_threads(&request.path, request.max_side, 1)
                .map_err(|error| error.root_cause().to_string())?;
            if let Some(cache) = cache
                && let Err(error) = cache.put(request, &made)
            {
                warn_unsaved(&error);
            }
            made
        }
    };
    Ok(render_image(made.image))
}

/// Pixels as `image` decodes them, as a picture GPUI can draw. GPUI draws BGRA pixels, with
/// straight alpha as `image` has them. A full-size photo has millions of pixels, so this runs in
/// the background too, and core swaps them, as the app's code isn't optimized in a debug build:
/// a loop of its own took a second for a full-size photo there.
pub fn render_image(mut pixels: RgbaImage) -> Arc<RenderImage> {
    swap_red_and_blue(&mut pixels);
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}

/// Says that thumbnails can't be kept on disk, such as when the disk is full: once, rather than
/// for every thumbnail. They're still shown.
fn warn_unsaved(error: &anyhow::Error) {
    static WARNED: AtomicBool = AtomicBool::new(false);
    if !WARNED.swap(true, Ordering::Relaxed) {
        eprintln!("warning: unable to keep thumbnails on disk: {error:#}");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs::{self, OpenOptions};

    use image::{Rgba, RgbaImage};

    use super::*;

    /// Overwrites a file with as many zero bytes, then gives it back its modified time, so it
    /// can't be read but looks unchanged in a listing.
    pub(crate) fn damage(path: &Path) {
        let metadata = fs::metadata(path).unwrap();
        fs::write(path, vec![0; metadata.len() as usize]).unwrap();
        let file = OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(metadata.modified().unwrap()).unwrap();
    }

    /// A request for a 256-pixel thumbnail of the file at `path`, as listed now.
    fn request_for(path: &Path) -> ThumbnailRequest {
        let metadata = fs::metadata(path).unwrap();
        ThumbnailRequest {
            path: path.to_path_buf(),
            size: Some(metadata.len()),
            modified: Some(metadata.modified().unwrap()),
            max_side: 256,
        }
    }

    fn picture(width: u32, height: u32) -> Arc<RenderImage> {
        Arc::new(RenderImage::new([Frame::new(RgbaImage::new(
            width, height,
        ))]))
    }

    fn request(name: &str, size: u64, side: u32) -> ThumbnailRequest {
        ThumbnailRequest {
            path: PathBuf::from(name),
            size: Some(size),
            modified: None,
            max_side: side,
        }
    }

    fn version(size: u64) -> FileVersion {
        FileVersion {
            size: Some(size),
            modified: None,
        }
    }

    #[test]
    fn stays_within_its_budget_by_dropping_the_least_recently_shown() {
        // Room for three 10x10 pictures of 400 bytes.
        let mut store = ThumbnailStore::new(1200);
        let [a, b, c, d] = [(); 4].map(|_| picture(10, 10));
        for (name, image) in [("a", &a), ("b", &b), ("c", &c)] {
            assert!(
                store
                    .insert(&request(name, 1, 256), Ok(image.clone()))
                    .is_empty()
            );
        }
        // a is shown again, so b is now the one shown least recently.
        store.lookup(Path::new("a"), version(1));

        let gone = store.insert(&request("d", 1, 256), Ok(d.clone()));

        assert_eq!(gone, [b]);
        assert_eq!(store.used(), 1200);
        assert!(store.needs(Path::new("b"), version(1), 256));
        for name in ["a", "c", "d"] {
            assert!(!store.needs(Path::new(name), version(1), 256), "{name}");
        }
    }

    #[test]
    fn replacing_a_thumbnail_gives_back_the_old_picture() {
        let mut store = ThumbnailStore::new(10_000);
        let small = picture(10, 10);
        store.insert(&request("a", 1, 256), Ok(small.clone()));
        let large = picture(20, 20);

        // Larger tiles want it at 512 pixels.
        let gone = store.insert(&request("a", 1, 512), Ok(large.clone()));

        assert_eq!(gone, [small]);
        assert_eq!(store.used(), 1600);
        assert_eq!(
            store.lookup(Path::new("a"), version(1)).picture,
            Some(large)
        );
    }

    #[test]
    fn shows_the_old_picture_until_the_right_one_is_made() {
        let mut store = ThumbnailStore::new(10_000);
        let old = picture(10, 10);
        store.insert(&request("a", 1, 256), Ok(old.clone()));

        // The tiles grew, and the file has changed since.
        assert!(store.needs(Path::new("a"), version(1), 512));
        assert!(store.needs(Path::new("a"), version(2), 256));
        assert_eq!(store.lookup(Path::new("a"), version(2)).picture, Some(old));
    }

    #[test]
    fn remembers_files_it_could_not_show_until_they_change() {
        let mut store = ThumbnailStore::new(10_000);
        store.insert(&request("a", 1, 256), Err("not a JPEG".to_owned()));

        // Another size wouldn't help.
        assert!(!store.needs(Path::new("a"), version(1), 512));
        let shown = store.lookup(Path::new("a"), version(1));
        assert_eq!(shown.failure.as_deref(), Some("not a JPEG"));
        assert_eq!(shown.picture, None);

        assert!(store.needs(Path::new("a"), version(2), 256));
        assert_eq!(store.lookup(Path::new("a"), version(2)).failure, None);
    }

    #[test]
    fn forgets_failures_on_request() {
        let mut store = ThumbnailStore::new(10_000);
        store.insert(&request("a", 1, 256), Err("in use".to_owned()));
        store.insert(&request("b", 1, 256), Ok(picture(10, 10)));

        store.forget_failures();

        assert!(store.needs(Path::new("a"), version(1), 256));
        assert!(!store.needs(Path::new("b"), version(1), 256));
        assert_eq!(store.used(), 400);
    }

    #[test]
    fn estimates_how_many_photos_fit() {
        let store = ThumbnailStore::new(MEMORY_BUDGET);

        // A 256x171 thumbnail takes about 171 KB.
        assert_eq!(store.capacity(256), 1536);
        assert_eq!(store.capacity(512), 384);
    }

    #[test]
    fn makes_pictures_with_the_colors_in_the_order_gpui_draws_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("red.png");
        RgbaImage::from_pixel(4, 2, Rgba([220, 20, 10, 255]))
            .save(&path)
            .unwrap();
        let request = ThumbnailRequest {
            path,
            size: Some(1),
            modified: None,
            max_side: 256,
        };

        let made = make(&request, None).unwrap();

        let size = made.size(0);
        assert_eq!((size.width.0, size.height.0), (4, 2));
        assert_eq!(made.as_bytes(0).unwrap()[..4], [10, 20, 220, 255]);
    }

    #[test]
    fn keeps_thumbnails_on_disk_and_uses_them_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ThumbnailCache::new(dir.path().join("thumbnails"), DISK_CACHE_LIMIT);
        let path = dir.path().join("red.png");
        RgbaImage::from_pixel(4, 2, Rgba([220, 20, 10, 255]))
            .save(&path)
            .unwrap();
        let request = request_for(&path);
        make(&request, Some(&cache)).unwrap();
        assert_eq!(fs::read_dir(cache.dir()).unwrap().count(), 1);

        // Only the thumbnail kept on disk can show the file now.
        damage(&path);
        assert!(make(&request, None).is_err());
        let made = make(&request, Some(&cache)).unwrap();

        let size = made.size(0);
        assert_eq!((size.width.0, size.height.0), (4, 2));
    }

    #[test]
    fn says_why_a_file_cannot_be_shown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.jpg");
        fs::write(&path, "not an image").unwrap();
        let request = ThumbnailRequest {
            path,
            size: Some(12),
            modified: None,
            max_side: 256,
        };

        assert_eq!(
            make(&request, None).unwrap_err(),
            "not a JPEG, PNG, HEIF or ARW image"
        );
    }

    #[test]
    fn shows_thumbnails_that_cannot_be_kept_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        // A file stands where the cache's folder should be, so nothing can be saved there.
        let blocked = dir.path().join("thumbnails");
        fs::write(&blocked, "in the way").unwrap();
        let cache = ThumbnailCache::new(&blocked, DISK_CACHE_LIMIT);
        let path = dir.path().join("red.png");
        RgbaImage::from_pixel(4, 2, Rgba([220, 20, 10, 255]))
            .save(&path)
            .unwrap();

        assert!(make(&request_for(&path), Some(&cache)).is_ok());
    }
}
