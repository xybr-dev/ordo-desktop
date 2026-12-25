//! The GPUI images of Theme background plates (T3.2b).
//!
//! A plate is turned into a [`RenderImage`] on the background executor, once
//! per plate. Theme resolution hands out one allocation per distinct plate, so
//! a plate is known by its address. Every surface shares the image, and each
//! window uploads its own texture of it.
//!
//! The app owns the images and their conversion tasks, and holds no plate. An
//! image is kept while its plate is alive, so no window loses a background it
//! still shows, and released at the next viewport paint or finished
//! conversion after that.

use std::sync::{Arc, Weak};

use gpui::{App, AppContext as _, Global, RenderImage, Task};
use rendering::{BackgroundPlate, DecodedImage, LOGICAL_HEIGHT, LOGICAL_WIDTH};

use crate::performance::hot_path::{self, HotPathKind};

struct Entry {
    plate: Weak<BackgroundPlate>,
    image: Option<Arc<RenderImage>>,
    _convert: Task<()>,
}

#[derive(Default)]
struct PlateImages {
    entries: Vec<Entry>,
    /// Conversions started so far.
    #[cfg(test)]
    started: usize,
}

impl Global for PlateImages {}

/// The plate's image, or `None` while it is still being made. The first
/// request starts the conversion, and every window repaints when it is done.
pub fn plate_image(plate: &Arc<BackgroundPlate>, cx: &mut App) -> Option<Arc<RenderImage>> {
    let asked = Arc::downgrade(plate);
    let images = cx.default_global::<PlateImages>();
    if let Some(entry) = images
        .entries
        .iter()
        .find(|entry| entry.plate.ptr_eq(&asked))
    {
        return entry.image.clone();
    }

    let source = asked.clone();
    let convert = cx.spawn(async move |cx| {
        // The plate is held only while its pixels are copied.
        let image = cx
            .background_spawn(
                async move { source.upgrade().and_then(|plate| render_image(&plate)) },
            )
            .await;
        cx.update(|cx| {
            let images = cx.default_global::<PlateImages>();
            let entry = images
                .entries
                .iter_mut()
                .find(|entry| entry.plate.strong_count() > 0 && entry.plate.ptr_eq(&asked));
            if let Some(entry) = entry {
                entry.image = image;
                cx.refresh_windows();
            }
            release_dead(cx);
        });
    });

    release_dead(cx);
    let images = cx.default_global::<PlateImages>();
    #[cfg(test)]
    {
        images.started += 1;
    }
    images.entries.push(Entry {
        plate: Arc::downgrade(plate),
        image: None,
        _convert: convert,
    });
    None
}

/// Keeps an image already made for `plate`, so no surface shows the fallback
/// color while one is converted.
pub(crate) fn adopt(plate: &Arc<BackgroundPlate>, image: Arc<RenderImage>, cx: &mut App) {
    let asked = Arc::downgrade(plate);
    let images = cx.default_global::<PlateImages>();
    match images
        .entries
        .iter_mut()
        .find(|entry| entry.plate.ptr_eq(&asked))
    {
        Some(entry) => {
            entry.image.get_or_insert(image);
        }
        None => images.entries.push(Entry {
            plate: asked,
            image: Some(image),
            _convert: Task::ready(()),
        }),
    }
}

/// Release the images of plates nothing shows any more. Cheap enough to call
/// on every paint, and it asks for no repaint.
pub(crate) fn release_dead(cx: &mut App) {
    let dead = |entry: &Entry| entry.plate.strong_count() == 0;
    if !cx
        .try_global::<PlateImages>()
        .is_some_and(|images| images.entries.iter().any(dead))
    {
        return;
    }
    let images = cx.default_global::<PlateImages>();
    let (gone, live): (Vec<_>, Vec<_>) = std::mem::take(&mut images.entries)
        .into_iter()
        .partition(dead);
    images.entries = live;
    for image in gone.into_iter().filter_map(|entry| entry.image) {
        // Deferred: a window that is painting now cannot release its atlas.
        cx.defer(move |cx| cx.drop_image(image, None));
    }
}

/// How many conversions have started, and how many images are tracked.
#[cfg(test)]
pub(crate) fn conversions_and_held(cx: &mut App) -> (usize, usize) {
    let images = cx.default_global::<PlateImages>();
    (images.started, images.entries.len())
}

pub(crate) fn render_image(plate: &BackgroundPlate) -> Option<Arc<RenderImage>> {
    hot_path::note(HotPathKind::ImageDecode);
    let pixels = image::RgbaImage::from_raw(LOGICAL_WIDTH, LOGICAL_HEIGHT, plate.rgba().to_vec())?;
    Some(texture(pixels))
}

/// The longest side of the GPUI image kept of a picture: four slide widths, so
/// it stays sharp on a scaled display.
const PICTURE_SIDE: u32 = 960;

/// The GPUI image of a decoded picture, small enough to hold.
pub(crate) fn picture_image(decoded: &DecodedImage) -> Option<Arc<RenderImage>> {
    let (width, height) = (decoded.width(), decoded.height());
    let mut pixels = image::RgbaImage::from_raw(width, height, decoded.rgba().to_vec())?;
    if width.max(height) > PICTURE_SIDE {
        pixels = image::DynamicImage::ImageRgba8(pixels)
            .thumbnail(PICTURE_SIDE, PICTURE_SIDE)
            .into_rgba8();
    }
    Some(texture(pixels))
}

fn texture(mut pixels: image::RgbaImage) -> Arc<RenderImage> {
    // GPUI images are BGRA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}
