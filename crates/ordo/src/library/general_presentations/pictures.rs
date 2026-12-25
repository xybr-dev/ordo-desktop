//! The pictures of an entry's image Slides: a file just chosen until the save
//! that stores it, and the pictures on screen, decoded.
//!
//! A chosen file stands in the edited content under an identity of its own.
//! Storage gives it another when it is saved, and every later save names that
//! one, so typing, Undo and Redo keep working on the content as edited.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    future::Future,
    rc::Rc,
    sync::Arc,
};

use domain::{
    identity::{
        GeneralPresentationId, HistorySessionId, ManagedAssetId, PresentationSlideId, RevisionId,
    },
    reusable_content::{PresentationContent, SlideContent},
};
use gpui::{
    App, AppContext as _, AsyncApp, BackgroundExecutor, Context, InteractiveElement as _,
    IntoElement, RenderImage, Styled as _, Task, canvas,
};
use rendering::MAXIMUM_IMAGE_PIXELS;
use storage::StorageError;
use ui::{environment::UiEnvironment, tokens};

use super::Presentations;
use crate::{
    library::{
        browser::Source,
        saving::Head,
        slides::{PictureBox, line},
    },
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
/// Said of a picture on screen beyond the most held.
pub(super) const PAST_THE_MOST: &str = "Scroll down to see this picture.";

struct Chosen {
    placeholder: ManagedAssetId,
    /// Dropped once stored.
    file: Option<Arc<PickedFile>>,
    stored: Option<ManagedAssetId>,
    /// Where the file is copied for storage, off the GPUI thread.
    executor: BackgroundExecutor,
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
    pub(super) fn choose(&self, file: PickedFile, executor: BackgroundExecutor) -> ManagedAssetId {
        let placeholder = file.asset;
        self.chosen.borrow_mut().push(Chosen {
            placeholder,
            file: Some(Arc::new(file)),
            stored: None,
            executor,
        });
        placeholder
    }

    /// Frees a file the content never took.
    pub(super) fn forget(&self, placeholder: ManagedAssetId) {
        let mut chosen = self.chosen.borrow_mut();
        chosen.retain(|held| held.placeholder != placeholder);
    }

    /// Whether a chosen file waits to be stored.
    pub(super) fn has_pending(&self) -> bool {
        self.chosen.borrow().iter().any(|held| held.file.is_some())
    }

    /// Gives each Slide whose chosen file is not stored the picture it has in
    /// `committed`, or none.
    pub(super) fn drop_pending(
        &self,
        content: &mut PresentationContent,
        committed: &PresentationContent,
    ) {
        for slide in &mut content.slides {
            let id = slide.id;
            if let SlideContent::Image { image, .. } = &mut slide.content
                && image.is_some_and(|image| self.file(image).is_some())
            {
                let before = committed.slides.iter().find(|held| held.id == id);
                *image = before.and_then(|held| match held.content {
                    SlideContent::Image { image, .. } => image,
                    SlideContent::Text { .. } => None,
                });
            }
        }
    }

    /// Frees the files waiting to be stored.
    pub(super) fn forget_pending(&self) {
        self.chosen.borrow_mut().retain(|held| held.file.is_none());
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
        let executor = self
            .chosen
            .borrow()
            .iter()
            .find(|held| held.placeholder == file.asset)
            .map(|held| held.executor.clone());
        let (source, chosen) = (self.source.clone(), self.chosen.clone());
        Box::pin(async move {
            // A file is up to 40 MB, too much to copy on the GPUI thread.
            let copied = file.clone();
            let upload = match executor {
                Some(executor) => executor.spawn(async move { copied.upload() }).await,
                None => copied.upload(),
            };
            let written = source.save_picture(id, content, slide, upload, session, expected);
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
    pub(super) async fn look(self, asset: ManagedAssetId, cx: &mut AsyncApp) -> Look {
        let Some(file) = self.file(asset) else {
            let read = self.source.read_picture(self.stored_as(asset));
            return stored_look(read, MISSING, DAMAGED, cx).await;
        };
        let drawn = cx
            .background_spawn(async move { drawable(&file.bytes) })
            .await;
        drawn.map_or(Look::Unavailable(DAMAGED), Look::Ready)
    }
}

/// A picture ready to draw: its own size, and a copy small enough to hold.
pub(crate) struct Drawable {
    pub size: (u32, u32),
    pub image: Arc<RenderImage>,
}

pub(crate) enum Look {
    Ready(Drawable),
    /// Why there is none to draw.
    Unavailable(&'static str),
}

/// The stored picture that `read` gives, decoded off the GPUI thread.
/// `broken` is said when storage has it not whole, and `undecodable` when its
/// bytes are no picture.
pub(crate) async fn stored_look(
    read: StoreFuture<Vec<u8>>,
    broken: &'static str,
    undecodable: &'static str,
    cx: &mut AsyncApp,
) -> Look {
    match read.await {
        Ok(bytes) => {
            let drawn = cx.background_spawn(async move { drawable(&bytes) });
            let drawn = drawn.await;
            drawn.map_or(Look::Unavailable(undecodable), Look::Ready)
        }
        Err(StorageError::NotFound { .. } | StorageError::AssetIntegrity { .. }) => {
            Look::Unavailable(broken)
        }
        Err(error) => {
            eprintln!("a Slide's picture could not be read: {error}");
            Look::Unavailable(UNREAD)
        }
    }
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

/// The decoded pictures of the Slides on screen. One is read at a time and a
/// read under way is finished, so the screen decodes at most one full-size
/// picture at once.
#[derive(Default)]
pub(crate) struct Shown {
    looks: HashMap<ManagedAssetId, Look>,
    /// Kept after a picture is dropped, so that its Slide is composed, and as
    /// tall, whether or not it is on screen.
    sizes: HashMap<ManagedAssetId, (u32, u32)>,
    /// The pictures wanted beyond the most held.
    past: Vec<ManagedAssetId>,
    reading: Option<(ManagedAssetId, Task<()>)>,
}

impl Shown {
    /// Reads what is wanted with `read`, in order and up to the limit, and
    /// drops the rest. `own` finds these pictures again in the view that holds
    /// them.
    pub(crate) fn request<E: 'static, F: Future<Output = Look> + 'static>(
        &mut self,
        wanted: &[ManagedAssetId],
        read: impl FnOnce(ManagedAssetId, AsyncApp) -> F + 'static,
        own: fn(&mut E) -> &mut Shown,
        cx: &mut Context<E>,
    ) {
        let mut most: Vec<ManagedAssetId> = Vec::new();
        self.past.clear();
        for asset in wanted {
            if most.contains(asset) {
                continue;
            }
            if most.len() < MOST_SHOWN_PICTURES {
                most.push(*asset);
            } else {
                self.past.push(*asset);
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
        if self.reading.is_some() {
            return;
        }
        let Some(&next) = most.iter().find(|asset| !self.looks.contains_key(asset)) else {
            return;
        };
        let task = cx.spawn(async move |editor, cx| {
            let look = read(next, cx.clone()).await;
            let _ = editor.update(cx, |editor, cx| {
                let shown = own(editor);
                shown.reading = None;
                if let Look::Ready(drawn) = &look {
                    shown.sizes.insert(next, drawn.size);
                }
                shown.looks.insert(next, look);
                cx.notify();
            });
        });
        self.reading = Some((next, task));
    }

    pub(crate) fn look(&self, asset: ManagedAssetId) -> Option<&Look> {
        self.looks.get(&asset)
    }

    /// The box of the picture `asset` of Slide `number`, saying over it,
    /// while the Slide is on screen, why it has none yet.
    pub(crate) fn picture_box(
        &self,
        on_screen: bool,
        asset: ManagedAssetId,
        number: usize,
        environment: UiEnvironment,
    ) -> PictureBox {
        let palette = tokens::palette(environment.appearance());
        let (image, why) = match self.look(asset) {
            Some(Look::Ready(drawn)) => (Some(drawn.image.clone()), None),
            Some(Look::Unavailable(why)) => {
                (None, Some((*why, palette.warning, "picture-trouble")))
            }
            None => {
                let why = if self.is_past_the_most(asset) {
                    PAST_THE_MOST
                } else {
                    "Loading its picture\u{2026}"
                };
                (None, Some((why, palette.text_muted, "loading")))
            }
        };
        let note = why.filter(|_| on_screen).map(|(why, color, selector)| {
            line(why, color, environment)
                .debug_selector(move || format!("reusable-{selector}-{number}"))
                .into_any_element()
        });
        PictureBox { image, note }
    }

    /// The picture's own size, once it has been read.
    pub(crate) fn size(&self, asset: ManagedAssetId) -> Option<(u32, u32)> {
        self.sizes.get(&asset).copied()
    }

    /// Whether `asset` is on screen but beyond the most held.
    pub(super) fn is_past_the_most(&self, asset: ManagedAssetId) -> bool {
        self.past.contains(&asset)
    }

    /// How many pictures are held decoded.
    #[cfg(test)]
    pub(crate) fn decoded(&self) -> usize {
        let ready = self
            .looks
            .values()
            .filter(|look| matches!(look, Look::Ready(_)));
        ready.count()
    }

    pub(crate) fn release(&mut self, cx: &mut App) {
        self.reading = None;
        for (_, look) in self.looks.drain() {
            release(look, cx);
        }
    }
}

/// Notes in `on_screen`, at each paint, whether the image Slide `id` is inside
/// the pane. The parent must be `relative`.
pub(crate) fn watch<E: 'static>(
    on_screen: &Rc<RefCell<HashSet<PresentationSlideId>>>,
    id: PresentationSlideId,
    cx: &mut Context<E>,
) -> impl IntoElement + use<E> {
    let (on_screen, weak) = (on_screen.clone(), cx.weak_entity());
    canvas(
        move |bounds, window, cx| {
            let inside = bounds.intersects(&window.content_mask().bounds);
            let changed = if inside {
                on_screen.borrow_mut().insert(id)
            } else {
                on_screen.borrow_mut().remove(&id)
            };
            if changed {
                cx.defer(move |cx| {
                    let _ = weak.update(cx, |_, cx| cx.notify());
                });
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
