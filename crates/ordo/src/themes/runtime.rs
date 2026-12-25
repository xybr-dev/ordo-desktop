//! Loading the default Theme and publishing it.
//!
//! [`ParishTheme`] is the one published value. It changes only when a load
//! finishes, and its generation changes only when what a slide looks like
//! does, so observers compare generations to drop frames and verdicts.

use std::{future::Future, io::Cursor, pin::Pin, rc::Rc, sync::Arc};

use domain::{
    identity::{ManagedAssetId, RevisionId, ThemeId},
    themes::{DegradedCause, ThemeFinding},
};
use gpui::{App, AppContext as _, AsyncApp, Entity, Global, RenderImage, Task};
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, metadata::Orientation};
use rendering::{
    BackgroundSource, DecodedImage, Frame, MAXIMUM_IMAGE_PIXELS, ResolvedTheme, TargetDensity,
    TemplateContent, UnavailableReason, render_template, resolve_theme,
};
use storage::{StorageError, ThemeRecord};

use crate::{
    performance::hot_path::{self, HotPathKind},
    plate_images,
    songs::{LibraryEvent, LibraryState, LibraryStore, StorageSlot},
};

/// A storage answer that has been asked for.
pub(crate) type StoreFuture<T> = Pin<Box<dyn Future<Output = Result<T, StorageError>>>>;

/// A background picture's bytes, or why there are none to use.
pub(crate) type Picture = Result<Vec<u8>, DegradedCause>;

/// Where the default Theme and its picture are read from. Asking must not
/// block: the answer arrives through the future.
pub(crate) trait ThemeSource {
    /// The parish default; `None` is Ordo Black.
    fn default_theme(&self) -> StoreFuture<Option<ThemeRecord>>;
    fn picture(&self, asset: ManagedAssetId) -> StoreFuture<Picture>;
}

/// A closed or never opened database has no parish Theme.
impl ThemeSource for StorageSlot {
    fn default_theme(&self) -> StoreFuture<Option<ThemeRecord>> {
        hot_path::note(HotPathKind::WorkerSend);
        match self.with(|storage| storage.default_theme()) {
            Some(answer) => Box::pin(answer),
            None => Box::pin(async { Ok(None) }),
        }
    }

    fn picture(&self, asset: ManagedAssetId) -> StoreFuture<Picture> {
        let slot = self.clone();
        Box::pin(async move {
            hot_path::note(HotPathKind::WorkerSend);
            let Some(read) = slot.with(|storage| storage.read_asset(asset)) else {
                return Ok(Err(DegradedCause::Missing));
            };
            match read.await {
                Ok(bytes) => Ok(Ok(bytes)),
                Err(StorageError::NotFound { .. }) => Ok(Err(DegradedCause::Missing)),
                // Storage reports an absent and a changed file alike, so only
                // after a failure are the files checked to tell them apart.
                Err(StorageError::AssetIntegrity { .. }) => {
                    let report = match slot.with(|storage| storage.verify_assets()) {
                        Some(check) => check.await.ok(),
                        None => None,
                    };
                    let absent = report.is_some_and(|report| report.missing.contains(&asset));
                    Ok(Err(if absent {
                        DegradedCause::Missing
                    } else {
                        DegradedCause::Corrupt
                    }))
                }
                Err(error) => Err(error),
            }
        })
    }
}

/// What the Songs workspace draws slides with. The default is Ordo Black.
#[derive(Clone, Default)]
pub struct ParishTheme {
    theme: Arc<ResolvedTheme>,
    identity: Option<(ThemeId, RevisionId)>,
    findings: Vec<ThemeFinding>,
    error: Option<StorageError>,
    generation: u64,
}

impl Global for ParishTheme {}

impl ParishTheme {
    pub fn theme(&self) -> &Arc<ResolvedTheme> {
        &self.theme
    }

    /// The parish Theme shown; `None` is Ordo Black.
    pub fn id(&self) -> Option<ThemeId> {
        self.identity.map(|(id, _)| id)
    }

    pub fn revision(&self) -> Option<RevisionId> {
        self.identity.map(|(_, revision)| revision)
    }

    pub fn findings(&self) -> &[ThemeFinding] {
        &self.findings
    }

    /// Why the last load failed, and what is shown is the Theme from before;
    /// or why only the picture could not be read, and the Theme is shown with
    /// its fallback color.
    pub fn error(&self) -> Option<&StorageError> {
        self.error.as_ref()
    }

    /// Changes when what a slide looks like changes.
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// The published value, or Ordo Black before anything was loaded.
pub fn parish_theme(cx: &App) -> ParishTheme {
    cx.try_global::<ParishTheme>().cloned().unwrap_or_default()
}

/// One logical frame of `content` in `theme`.
pub fn compose(
    content: &TemplateContent,
    theme: &ResolvedTheme,
) -> Result<Frame, UnavailableReason> {
    render_template(content, theme, TargetDensity::SCALE_100)
        .map(|(frame, _)| frame)
        .map_err(UnavailableReason::from)
}

struct ThemeLoader {
    source: Rc<dyn ThemeSource>,
    /// The load in flight. Replacing it cancels the older one, so an older
    /// answer can never land after a newer one.
    load: Option<Task<()>>,
}

impl Global for ThemeLoader {}

/// Makes `source` the place Themes are loaded from. Loads nothing yet.
pub(crate) fn install_source(source: Rc<dyn ThemeSource>, cx: &mut App) {
    cx.set_global(ThemeLoader { source, load: None });
    cx.on_app_quit(|cx| {
        cx.global_mut::<ThemeLoader>().load = None;
        async {}
    })
    .detach();
}

/// Loads Themes from the parish database held in `slot`.
pub fn install(slot: StorageSlot, cx: &mut App) {
    install_source(Rc::new(slot), cx);
}

/// Loads the default Theme once `store` has opened the database.
pub fn follow(store: &Entity<LibraryStore>, cx: &mut App) {
    if *store.read(cx).state() == LibraryState::Ready {
        refresh(cx);
        return;
    }
    let mut loaded = false;
    cx.subscribe(store, move |store, _: &LibraryEvent, cx| {
        if !loaded && *store.read(cx).state() == LibraryState::Ready {
            loaded = true;
            refresh(cx);
        }
    })
    .detach();
}

/// Loads the default Theme again, after a write to it. Does nothing when no
/// source was installed.
pub fn refresh(cx: &mut App) {
    let Some(source) = cx
        .try_global::<ThemeLoader>()
        .map(|loader| loader.source.clone())
    else {
        return;
    };
    let load = cx.spawn(async move |cx| {
        let loaded = load(source.as_ref(), cx).await;
        cx.update(|cx| publish(loaded, cx));
    });
    cx.global_mut::<ThemeLoader>().load = Some(load);
}

/// A Theme ready to be shown: resolved, with its plate already an image.
pub(crate) struct Loaded {
    pub(crate) theme: Arc<ResolvedTheme>,
    identity: Option<(ThemeId, RevisionId)>,
    pub(crate) findings: Vec<ThemeFinding>,
    pub(crate) image: Option<Arc<RenderImage>>,
    /// Why the picture could not be read, when the Theme goes without it.
    pub(crate) unread: Option<StorageError>,
}

async fn load(source: &dyn ThemeSource, cx: &mut AsyncApp) -> Result<Loaded, StorageError> {
    let Some(record) = source.default_theme().await? else {
        return Ok(Loaded {
            theme: Arc::default(),
            identity: None,
            findings: Vec::new(),
            image: None,
            unread: None,
        });
    };
    Ok(resolve_record(source, record, cx).await)
}

/// Reads `record`'s picture and resolves the Theme off the GPUI thread.
pub(crate) async fn resolve_record(
    source: &(impl ThemeSource + ?Sized),
    record: ThemeRecord,
    cx: &mut AsyncApp,
) -> Loaded {
    let (picture, unread) = match &record.background {
        Some(asset) => match source.picture(asset.id).await {
            Ok(picture) => (picture, None),
            // Locked or not permitted: the rest of the Theme still applies.
            Err(error) => (Err(DegradedCause::Missing), Some(error)),
        },
        None => (Err(DegradedCause::Missing), None),
    };
    cx.background_spawn(async move {
        let resolved = resolve_theme(&record.theme, &OnePicture(picture));
        Loaded {
            image: resolved
                .theme
                .plate()
                .and_then(|plate| plate_images::render_image(plate)),
            identity: Some((record.theme.id(), record.theme.revision())),
            findings: resolved.findings,
            theme: Arc::new(resolved.theme),
            unread,
        }
    })
    .await
}

fn publish(loaded: Result<Loaded, StorageError>, cx: &mut App) {
    let now = parish_theme(cx);
    let next = match loaded {
        Err(error) => {
            eprintln!("the parish default Theme did not load: {error}");
            ParishTheme {
                error: Some(error),
                ..now.clone()
            }
        }
        Ok(loaded) => {
            if let Some(error) = &loaded.unread {
                eprintln!("the parish Theme's picture could not be read: {error}");
            }
            let swapped = loaded.theme != now.theme;
            if swapped && let (Some(plate), Some(image)) = (loaded.theme.plate(), loaded.image) {
                plate_images::adopt(plate, image, cx);
            }
            ParishTheme {
                theme: if swapped {
                    loaded.theme
                } else {
                    now.theme.clone()
                },
                identity: loaded.identity,
                findings: loaded.findings,
                error: loaded.unread,
                generation: now.generation + u64::from(swapped),
            }
        }
    };
    if next.generation == now.generation
        && next.identity == now.identity
        && next.findings == now.findings
        && next.error == now.error
    {
        return;
    }
    cx.set_global(next);
    // Deferred, so the observers have dropped the old Theme's frames first.
    cx.defer(plate_images::release_dead);
}

/// Publishes `theme` at once, so a test can swap while work is in flight.
#[cfg(test)]
pub(crate) fn publish_now(theme: &domain::themes::Theme, cx: &mut App) {
    let resolved = resolve_theme(theme, &OnePicture(Err(DegradedCause::Missing)));
    publish(
        Ok(Loaded {
            theme: Arc::new(resolved.theme),
            identity: None,
            findings: resolved.findings,
            image: None,
            unread: None,
        }),
        cx,
    );
}

/// The one picture a Theme's background names.
struct OnePicture(Picture);

impl BackgroundSource for OnePicture {
    fn load(&self, _: ManagedAssetId) -> Result<Arc<DecodedImage>, DegradedCause> {
        match &self.0 {
            Ok(bytes) => decode(bytes).map(Arc::new),
            Err(cause) => Err(*cause),
        }
    }
}

fn decode(bytes: &[u8]) -> Result<DecodedImage, DegradedCause> {
    decode_within(bytes, MAXIMUM_IMAGE_PIXELS)
}

/// Decodes a PNG or JPEG file of at most `limit` pixels. The size is checked
/// from the header, before any pixel is read.
pub(super) fn decode_within(bytes: &[u8], limit: u64) -> Result<DecodedImage, DegradedCause> {
    hot_path::note(HotPathKind::ImageDecode);
    let corrupt = |_| DegradedCause::Corrupt;
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| DegradedCause::Corrupt)?;
    match reader.format() {
        Some(ImageFormat::Png) => {}
        Some(ImageFormat::Jpeg) if jpeg_is_whole(bytes) => {}
        _ => return Err(DegradedCause::Corrupt),
    }
    let mut decoder = reader.into_decoder().map_err(corrupt)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > limit {
        return Err(DegradedCause::Corrupt);
    }
    // A turn that cannot be read leaves the picture as stored.
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(corrupt)?;
    picture.apply_orientation(turn);
    let pixels = picture.into_rgba8();
    let (width, height) = pixels.dimensions();
    DecodedImage::new(width, height, pixels.into_raw()).map_err(|_| DegradedCause::Corrupt)
}

/// Whether a JPEG file has its end marker after its first scan. The decoder
/// fills in a cut file with grey instead of refusing it.
///
/// Segments are stepped over by their length, so the markers of an embedded
/// thumbnail are not taken for the picture's own.
fn jpeg_is_whole(bytes: &[u8]) -> bool {
    // Past the start-of-image marker.
    let mut at = 2;
    loop {
        match bytes.get(at..) {
            Some([0xFF, 0xDA, scan @ ..]) => {
                return scan.windows(2).any(|pair| pair == [0xFF, 0xD9]);
            }
            Some([0xFF, 0xD9, ..]) | None | Some([]) => return false,
            // A marker that has no length.
            Some([0xFF, 0x01 | 0xD0..=0xD8, ..]) => at += 2,
            // A fill byte, or a stray one the decoder also passes over.
            Some([0xFF, 0xFF, ..]) => at += 1,
            Some([0xFF, _, high, low, ..]) => {
                at += 2 + usize::from(u16::from_be_bytes([*high, *low]));
            }
            Some([0xFF, ..]) => return false,
            Some(_) => at += 1,
        }
    }
}
