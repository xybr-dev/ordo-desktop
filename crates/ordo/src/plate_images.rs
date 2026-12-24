//! The GPUI images of Theme background plates (T3.2b).
//!
//! A plate is turned into the image GPUI paints on the background executor,
//! once per distinct plate digest, and every surface shares that one upload.
//! The app owns the images and their conversion tasks; both are dropped with
//! it, or when a newer plate evicts them.

use std::sync::Arc;

use gpui::{App, AppContext as _, Global, RenderImage, Task};
use rendering::{BackgroundPlate, LOGICAL_HEIGHT, LOGICAL_WIDTH};

use crate::performance::hot_path::{self, HotPathKind};

/// Most plate images held at once: a view shows only a few Themes, and each
/// image costs about 8 MB.
pub const PLATE_IMAGE_CAPACITY: usize = 8;

struct Entry {
    digest: u64,
    image: Option<Arc<RenderImage>>,
    _convert: Task<()>,
}

/// Least recently used first.
#[derive(Default)]
struct PlateImages(Vec<Entry>);

impl Global for PlateImages {}

/// The plate's image, or `None` while it is still being made. The first
/// request starts the conversion, and every window repaints when it is done.
pub fn plate_image(plate: &Arc<BackgroundPlate>, cx: &mut App) -> Option<Arc<RenderImage>> {
    let digest = plate.digest();
    let entries = &mut cx.default_global::<PlateImages>().0;
    if let Some(at) = entries.iter().position(|entry| entry.digest == digest) {
        let entry = entries.remove(at);
        let image = entry.image.clone();
        entries.push(entry);
        return image;
    }

    let plate = Arc::clone(plate);
    let convert = cx.spawn(async move |cx| {
        let image = cx
            .background_spawn(async move { render_image(&plate) })
            .await;
        cx.update(|cx| {
            let entries = &mut cx.default_global::<PlateImages>().0;
            if let Some(entry) = entries.iter_mut().find(|entry| entry.digest == digest) {
                entry.image = image;
                cx.refresh_windows();
            }
        });
    });
    let entries = &mut cx.default_global::<PlateImages>().0;
    entries.push(Entry {
        digest,
        image: None,
        _convert: convert,
    });
    if entries.len() > PLATE_IMAGE_CAPACITY
        && let Some(image) = entries.remove(0).image
    {
        // Deferred: a window that is painting now cannot release its atlas.
        cx.defer(move |cx| cx.drop_image(image, None));
    }
    None
}

fn render_image(plate: &BackgroundPlate) -> Option<Arc<RenderImage>> {
    hot_path::note(HotPathKind::ImageDecode);
    let mut pixels =
        image::RgbaImage::from_raw(LOGICAL_WIDTH, LOGICAL_HEIGHT, plate.rgba().to_vec())?;
    // GPUI images are BGRA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}
