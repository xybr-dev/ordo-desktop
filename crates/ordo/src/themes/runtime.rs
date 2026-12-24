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
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader};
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

    /// Why the last load failed. What is shown is then the Theme from before.
    pub fn error(&self) -> Option<&StorageError> {
        self.error.as_ref()
    }

    /// Changes with every swap of the Theme.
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

/// A Theme ready to be published: resolved, with its plate already an image.
struct Loaded {
    theme: Arc<ResolvedTheme>,
    identity: Option<(ThemeId, RevisionId)>,
    findings: Vec<ThemeFinding>,
    image: Option<Arc<RenderImage>>,
}

async fn load(source: &dyn ThemeSource, cx: &mut AsyncApp) -> Result<Loaded, StorageError> {
    let Some(record) = source.default_theme().await? else {
        return Ok(Loaded {
            theme: Arc::default(),
            identity: None,
            findings: Vec::new(),
            image: None,
        });
    };
    let picture = match &record.background {
        Some(asset) => source.picture(asset.id).await?,
        None => Err(DegradedCause::Missing),
    };
    Ok(cx
        .background_spawn(async move {
            let resolved = resolve_theme(&record.theme, &OnePicture(picture));
            Loaded {
                image: resolved
                    .theme
                    .plate()
                    .and_then(|plate| plate_images::render_image(plate)),
                identity: Some((record.theme.id(), record.theme.revision())),
                findings: resolved.findings,
                theme: Arc::new(resolved.theme),
            }
        })
        .await)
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
            let same = loaded.identity == now.identity
                && loaded.findings == now.findings
                && loaded.theme == now.theme;
            if let (Some(plate), Some(image)) = (loaded.theme.plate(), loaded.image) {
                plate_images::adopt(plate, image, cx);
            }
            ParishTheme {
                theme: if same {
                    now.theme.clone()
                } else {
                    loaded.theme
                },
                identity: loaded.identity,
                findings: loaded.findings,
                error: None,
                generation: now.generation + u64::from(!same),
            }
        }
    };
    if next.generation == now.generation && next.error == now.error {
        return;
    }
    cx.set_global(next);
    cx.refresh_windows();
}

/// The one picture a Theme's background names.
struct OnePicture(Picture);

impl BackgroundSource for OnePicture {
    fn load(&self, _: ManagedAssetId) -> Result<DecodedImage, DegradedCause> {
        match &self.0 {
            Ok(bytes) => decode(bytes),
            Err(cause) => Err(*cause),
        }
    }
}

/// Decodes a PNG or JPEG file. The size is checked from the header, before
/// any pixel is read.
fn decode(bytes: &[u8]) -> Result<DecodedImage, DegradedCause> {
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
    let decoder = reader.into_decoder().map_err(corrupt)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAXIMUM_IMAGE_PIXELS {
        return Err(DegradedCause::Corrupt);
    }
    let pixels = DynamicImage::from_decoder(decoder)
        .map_err(corrupt)?
        .into_rgba8()
        .into_raw();
    DecodedImage::new(width, height, pixels).map_err(|_| DegradedCause::Corrupt)
}

/// Whether a JPEG file has its end marker after its last scan. The decoder
/// fills in a cut file with grey instead of refusing it.
fn jpeg_is_whole(bytes: &[u8]) -> bool {
    bytes
        .windows(2)
        .rposition(|pair| pair == [0xFF, 0xDA])
        .and_then(|scan| bytes.get(scan..))
        .is_some_and(|rest| rest.windows(2).any(|pair| pair == [0xFF, 0xD9]))
}
