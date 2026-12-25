//! The pictures of an entry's image Slides: a file just chosen until the save
//! that stores it, and the pictures on screen, decoded.
//!
//! A chosen file stands in the edited content under an identity of its own.
//! Storage gives it another when it is saved, and every later save names that
//! one, so typing, Undo and Redo keep working on the content as edited.

use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

use domain::{
    identity::{
        GeneralPresentationId, HistorySessionId, ManagedAssetId, PresentationSlideId, RevisionId,
    },
    reusable_content::{PresentationContent, SlideContent},
};
use gpui::{App, AppContext as _, AsyncApp, Context, RenderImage, Task};
use rendering::MAXIMUM_IMAGE_PIXELS;
use storage::StorageError;

use super::{PresentationEditor, Presentations};
use crate::{
    library::{browser::Source, saving::Head},
    songs::import_review::FilePicker,
    themes::{
        editor::picture::PickedFile,
        runtime::{StoreFuture, decode_within},
    },
};

/// The most pictures held decoded: more image Slides than a window shows at
/// once, at a few megabytes each.
pub(super) const MOST_SHOWN_PICTURES: usize = 8;
/// The longest side of a decoded picture: four slide widths, so it stays sharp
/// on a scaled display.
const PREVIEW_SIDE: u32 = 960;

/// Said of a picture storage cannot give back whole.
const MISSING: &str = "Its picture is missing from storage or damaged. Replace it.";
const UNREAD: &str = "Its picture couldn\u{2019}t be read.";
const DAMAGED: &str = "Its picture is damaged. Replace it.";

struct Chosen {
    placeholder: ManagedAssetId,
    /// Dropped once stored.
    file: Option<Arc<PickedFile>>,
    stored: Option<ManagedAssetId>,
}

/// What an entry's editor and its writes share about pictures.
#[derive(Clone)]
pub(crate) struct Pictures {
    source: Rc<dyn Source<Presentations>>,
    picker: Rc<dyn FilePicker>,
    chosen: Rc<RefCell<Vec<Chosen>>>,
}

impl Pictures {
    pub(super) fn new(source: Rc<dyn Source<Presentations>>, picker: Rc<dyn FilePicker>) -> Self {
        Self {
            source,
            picker,
            chosen: Rc::default(),
        }
    }

    pub(super) fn picker(&self) -> Rc<dyn FilePicker> {
        self.picker.clone()
    }

    /// Holds a chosen file until a save stores it, and answers the identity it
    /// has in the content until then.
    pub(super) fn choose(&self, file: PickedFile) -> ManagedAssetId {
        let placeholder = file.asset;
        self.chosen.borrow_mut().push(Chosen {
            placeholder,
            file: Some(Arc::new(file)),
            stored: None,
        });
        placeholder
    }

    /// The chosen file not stored yet that stands as `asset`.
    fn file(&self, asset: ManagedAssetId) -> Option<Arc<PickedFile>> {
        let chosen = self.chosen.borrow();
        let found = chosen.iter().find(|held| held.placeholder == asset)?;
        found.file.clone()
    }

    /// The identity storage knows `asset` by.
    fn stored_as(&self, asset: ManagedAssetId) -> ManagedAssetId {
        let chosen = self.chosen.borrow();
        let found = chosen.iter().find(|held| held.placeholder == asset);
        found.and_then(|held| held.stored).unwrap_or(asset)
    }

    /// The Slide whose chosen file is not stored yet. There is at most one: no
    /// other is chosen until it is.
    pub(super) fn storing(&self, content: &PresentationContent) -> Option<PresentationSlideId> {
        content.slides.iter().find_map(|slide| match slide.content {
            SlideContent::Image {
                image: Some(image), ..
            } => self.file(image).map(|_| slide.id),
            _ => None,
        })
    }

    /// Saves the edited content, and with it a chosen file not stored yet.
    pub(super) fn save(
        &self,
        id: GeneralPresentationId,
        mut content: PresentationContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<PresentationContent>> {
        for slide in &mut content.slides {
            if let SlideContent::Image {
                image: Some(image), ..
            } = &mut slide.content
            {
                *image = self.stored_as(*image);
            }
        }
        let pending = content.slides.iter().find_map(|slide| match slide.content {
            SlideContent::Image {
                image: Some(image), ..
            } => self.file(image).map(|file| (slide.id, file)),
            _ => None,
        });
        let Some((slide, file)) = pending else {
            return self.source.save(id, content, session, expected);
        };
        let written =
            self.source
                .save_picture(id, content, slide, file.upload(), session, expected);
        let chosen = self.chosen.clone();
        Box::pin(async move {
            let head = written.await?;
            let stored = head
                .state
                .content
                .slides
                .iter()
                .find(|held| held.id == slide);
            if let Some(SlideContent::Image { image, .. }) = stored.map(|held| &held.content) {
                let mut chosen = chosen.borrow_mut();
                if let Some(held) = chosen
                    .iter_mut()
                    .find(|held| held.placeholder == file.asset)
                {
                    held.stored = *image;
                    held.file = None;
                }
            }
            Ok(head)
        })
    }

    /// Reads and decodes the picture that stands as `asset`.
    async fn look(self, asset: ManagedAssetId, cx: &mut AsyncApp) -> Look {
        let drawn = if let Some(file) = self.file(asset) {
            cx.background_spawn(async move { drawable(&file.bytes) })
                .await
        } else {
            match self.source.read_picture(self.stored_as(asset)).await {
                Ok(bytes) => cx.background_spawn(async move { drawable(&bytes) }).await,
                Err(StorageError::NotFound { .. } | StorageError::AssetIntegrity { .. }) => {
                    return Look::Unavailable(MISSING);
                }
                Err(error) => {
                    eprintln!("a presentation's picture could not be read: {error}");
                    return Look::Unavailable(UNREAD);
                }
            }
        };
        drawn.map_or(Look::Unavailable(DAMAGED), Look::Ready)
    }
}

/// A picture ready to draw: its own size, and a copy small enough to hold.
pub(super) struct Drawable {
    pub size: (u32, u32),
    pub image: Arc<RenderImage>,
}

pub(super) enum Look {
    Ready(Drawable),
    /// Why there is none to draw.
    Unavailable(&'static str),
}

fn drawable(bytes: &[u8]) -> Option<Drawable> {
    let decoded = decode_within(bytes, MAXIMUM_IMAGE_PIXELS).ok()?;
    let size = (decoded.width(), decoded.height());
    let mut pixels = image::RgbaImage::from_raw(size.0, size.1, decoded.rgba().to_vec())?;
    if size.0.max(size.1) > PREVIEW_SIDE {
        pixels = image::DynamicImage::ImageRgba8(pixels)
            .thumbnail(PREVIEW_SIDE, PREVIEW_SIDE)
            .into_rgba8();
    }
    // GPUI images are BGRA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
    Some(Drawable { size, image })
}

/// Takes a picture's texture back from every window.
fn release(look: Look, cx: &mut App) {
    if let Look::Ready(drawn) = look {
        // Deferred: a window that is painting now cannot release its atlas.
        cx.defer(move |cx| cx.drop_image(drawn.image, None));
    }
}

/// The decoded pictures of the Slides on screen. One is read at a time, so that
/// at most one full-size picture is in memory.
#[derive(Default)]
pub(super) struct Shown {
    looks: HashMap<ManagedAssetId, Look>,
    reading: Option<(ManagedAssetId, Task<()>)>,
}

impl Shown {
    /// Reads what is wanted, in order and up to the limit, and drops the rest.
    pub(super) fn request(
        &mut self,
        wanted: &[ManagedAssetId],
        pictures: &Pictures,
        cx: &mut Context<PresentationEditor>,
    ) {
        let mut most: Vec<ManagedAssetId> = Vec::new();
        for asset in wanted {
            if most.len() < MOST_SHOWN_PICTURES && !most.contains(asset) {
                most.push(*asset);
            }
        }
        let unwanted: Vec<ManagedAssetId> = self
            .looks
            .keys()
            .filter(|asset| !most.contains(asset))
            .copied()
            .collect();
        for asset in unwanted {
            if let Some(look) = self.looks.remove(&asset) {
                release(look, cx);
            }
        }
        if self
            .reading
            .as_ref()
            .is_some_and(|(asset, _)| !most.contains(asset))
        {
            self.reading = None;
        }
        if self.reading.is_some() {
            return;
        }
        let Some(&next) = most.iter().find(|asset| !self.looks.contains_key(asset)) else {
            return;
        };
        let pictures = pictures.clone();
        let task = cx.spawn(async move |editor, cx| {
            let look = pictures.look(next, cx).await;
            let _ = editor.update(cx, |editor, cx| {
                let shown = editor.shown_mut();
                shown.reading = None;
                shown.looks.insert(next, look);
                cx.notify();
            });
        });
        self.reading = Some((next, task));
    }

    pub(super) fn look(&self, asset: ManagedAssetId) -> Option<&Look> {
        self.looks.get(&asset)
    }

    /// How many pictures are held decoded.
    #[cfg(test)]
    pub(super) fn decoded(&self) -> usize {
        let ready = self
            .looks
            .values()
            .filter(|look| matches!(look, Look::Ready(_)));
        ready.count()
    }

    pub(super) fn release(&mut self, cx: &mut App) {
        self.reading = None;
        for (_, look) in self.looks.drain() {
            release(look, cx);
        }
    }
}
