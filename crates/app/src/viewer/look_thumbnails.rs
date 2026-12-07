//! The looks' thumbnails, for the looks strip under the photo and the look at the top of the edit
//! panel: each look alone on a small picture of the photo edited, the photo as it is for None,
//! and the last edit left for Previous. They're made in the background of the photo's fitted
//! picture, turned and cropped as the edit says, shrunk to [`THUMBNAIL_SIDE`], which is kept, so
//! a look saved later gets its own; a look deleted lets go of its. Another photo, as another
//! format of the shot edited alone, gets thumbnails of its own, and so does a crop or a turn.
//!
//! The strip and the panel observe it, and draw what's made so far. Thumbnails let go of may have
//! copies on the GPU, which the viewer frees as it next draws ([`LookThumbnails::take_retired`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, ImageId, RenderImage, Task};
use imangoe_core::geometry::Geometry;
use imangoe_core::grade::{Edit, Grade, Pipeline};

use super::edit::Picked;
use super::my_looks;
use super::pictures::{self, Picture};

/// The longer side of the picture the looks' thumbnails are made of, in pixels: a tile's width at
/// twice the scale, and some.
pub const THUMBNAIL_SIDE: u32 = 288;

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

/// The thumbnails of the looks, made of a picture of the photo.
#[derive(Default)]
pub struct LookThumbnails {
    /// The last edit left, which Previous's thumbnail shows.
    previous_edit: Option<Edit>,
    /// The photo they're made of, and the picture of it, by its image's id, the longer side of
    /// the part of it they show, and how the edit turned and cropped it.
    source: Option<(PathBuf, ImageId, u32, Geometry)>,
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
    /// Thumbnails let go of, whose copies on the GPU go as the viewer next draws.
    retired: Vec<Arc<RenderImage>>,
}

impl LookThumbnails {
    /// Thumbnails yet to be made, with `previous`, the last edit left, for Previous's.
    pub fn new(previous: Option<Edit>) -> Self {
        Self {
            previous_edit: previous,
            ..Self::default()
        }
    }

    /// The photo as it is, for None.
    pub fn none(&self) -> Option<Arc<RenderImage>> {
        self.none.clone()
    }

    /// The photo with the last edit left, for Previous.
    pub fn previous(&self) -> Option<Arc<RenderImage>> {
        self.previous.clone()
    }

    /// The thumbnail of the built-in look at `at` among `looks()`, once it's made.
    pub fn look(&self, at: usize) -> Option<Arc<RenderImage>> {
        self.looks.get(at).cloned().flatten()
    }

    /// The thumbnail of the look of My looks with the id `id`, once it's made.
    pub fn mine(&self, id: u64) -> Option<Arc<RenderImage>> {
        self.mine
            .iter()
            .find(|(made, _)| *made == id)
            .and_then(|(_, image)| image.clone())
    }

    /// The thumbnail of the look picked, or of the photo as it is for none.
    pub fn of(&self, look: Option<&Picked>) -> Option<Arc<RenderImage>> {
        match look {
            None => self.none(),
            Some(Picked::BuiltIn(at)) => self.look(*at),
            Some(Picked::Mine { id, .. }) => self.mine(*id),
        }
    }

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

    /// Makes the thumbnails of `source`, a picture of the photo at `photo`, whose full size is
    /// `full`, upright, of the part of it `geometry` keeps, turned as it says, unless they're
    /// made of a picture of it as good already. Another photo, as another format of the shot,
    /// gets thumbnails of its own, and so does another crop or turn.
    pub fn set_source(
        &mut self,
        photo: &Path,
        source: &Picture,
        full: (u32, u32),
        geometry: Geometry,
        cx: &mut Context<Self>,
    ) {
        // The longer side of the part kept, in the picture's pixels.
        let shown = {
            let (width, height) = full;
            let (kept_width, kept_height) = geometry.frame(full);
            let part = f64::from(kept_width.max(kept_height)) / f64::from(width.max(height).max(1));
            (f64::from(source.side) * part).round() as u32
        };
        if let Some((made_of, id, side, made_with)) = &self.source
            && made_of == photo
            && *made_with == geometry
            && (*id == source.image.id || *side >= THUMBNAIL_SIDE || shown <= *side)
        {
            return;
        }
        self.source = Some((photo.to_path_buf(), source.image.id, shown, geometry));
        let source = source.clone();
        let previous = self.previous_edit.clone();
        let mine = grades_of_mine(cx);
        let make = cx.background_spawn(async move {
            let framed = pictures::framed(&source, &geometry)?;
            let small = pictures::shrink(&framed, THUMBNAIL_SIDE)?;
            // The frame at full size, of which the small picture is a part as large as the
            // pictures' scale.
            let (width, height) = geometry.frame(full);
            let full_side = width.max(height);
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
        self.making_mine = None;
        self.making = Some(cx.spawn(async move |thumbnails, cx| {
            let made = make.await;
            let _ = thumbnails.update(cx, |thumbnails, cx| {
                thumbnails.making = None;
                if let Some(made) = made {
                    thumbnails.take(made);
                    // Looks saved meanwhile.
                    thumbnails.make_mine(cx);
                    cx.notify();
                }
            });
        }));
    }

    fn take(&mut self, made: Made) {
        let old = self.all();
        self.retired.extend(old);
        self.small = Some((made.none.clone(), made.scale));
        self.none = Some(made.none.image);
        self.previous = made.previous.map(|picture| picture.image);
        self.looks = made
            .looks
            .into_iter()
            .map(|picture| picture.map(|picture| picture.image))
            .collect();
        self.mine = made
            .mine
            .into_iter()
            .map(|(id, picture)| (id, picture.map(|picture| picture.image)))
            .collect();
    }

    /// Makes the thumbnails of My looks that have none, of the picture the others were made of,
    /// unless they're being made already: a look just saved gets its own.
    pub fn make_mine(&mut self, cx: &mut Context<Self>) {
        if self.making.is_some() || self.making_mine.is_some() {
            return;
        }
        let Some((small, scale)) = self.small.clone() else {
            return;
        };
        let wanted: Vec<(u64, Vec<Grade>)> = grades_of_mine(cx)
            .into_iter()
            .filter(|(id, _)| !self.mine.iter().any(|(made, _)| made == id))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let make = cx.background_spawn(async move { thumbnails_of_mine(&small, scale, &wanted) });
        self.making_mine = Some(cx.spawn(async move |thumbnails, cx| {
            let made = make.await;
            let _ = thumbnails.update(cx, |thumbnails, cx| {
                thumbnails.making_mine = None;
                let kept: Vec<u64> = my_looks::mine(cx).iter().map(|look| look.id).collect();
                for (id, picture) in made {
                    let image = picture.map(|picture| picture.image);
                    if kept.contains(&id) {
                        thumbnails.mine.push((id, image));
                    } else {
                        // Deleted while it was made.
                        thumbnails.retired.extend(image);
                    }
                }
                // Looks saved meanwhile.
                thumbnails.make_mine(cx);
                cx.notify();
            });
        }));
    }

    /// The look of My looks with the id `id` was deleted: its thumbnail goes. An edit made with
    /// it stays as it is.
    pub fn forget_mine(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(at) = self.mine.iter().position(|(made, _)| *made == id) {
            let (_, image) = self.mine.remove(at);
            self.retired.extend(image);
            cx.notify();
        }
    }

    /// The thumbnails let go of since this was last asked, whose copies on the GPU can go.
    pub fn take_retired(&mut self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut self.retired)
    }

    /// Lets go of every thumbnail, as edit mode ends, and hands them over: their copies on the
    /// GPU are for the caller to free.
    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.making = None;
        self.making_mine = None;
        let mut images = self.take_retired();
        images.extend(self.all());
        images
    }

    /// Whether the thumbnails of None and every look are made, for a test.
    #[cfg(test)]
    pub fn are_made(&self) -> bool {
        self.none.is_some() && !self.looks.is_empty() && self.looks.iter().all(Option::is_some)
    }

    /// The photo the thumbnails are made of, for a test.
    #[cfg(test)]
    pub fn made_of(&self) -> Option<&Path> {
        self.source.as_ref().map(|(photo, ..)| photo.as_path())
    }
}
