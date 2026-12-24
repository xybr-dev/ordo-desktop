//! The GPUI images of Theme background plates (T3.2b).
//!
//! A plate is turned into a [`RenderImage`] on the background executor, once
//! per distinct picture. Every surface shares that image, and each window
//! uploads its own texture of it.
//!
//! The app owns the images and their conversion tasks. An image is kept while
//! any plate that asked for it is alive, so no window loses a background it
//! still shows. The rest are released when the next new plate arrives.

use std::sync::{Arc, Weak};

use gpui::{App, AppContext as _, Global, RenderImage, Task};
use rendering::{BackgroundPlate, LOGICAL_HEIGHT, LOGICAL_WIDTH};

use crate::performance::hot_path::{self, HotPathKind};

struct Entry {
    /// Which conversion this is, so its result finds it again.
    serial: u64,
    digest: u64,
    /// Every distinct plate that asked for this picture. Equal plates can be
    /// separate allocations.
    plates: Vec<Weak<BackgroundPlate>>,
    image: Option<Arc<RenderImage>>,
    _convert: Task<()>,
}

impl Entry {
    fn is_live(&self) -> bool {
        self.plates.iter().any(|plate| plate.strong_count() > 0)
    }

    /// Whether this entry's picture is the one `plate` holds. Remembers a new
    /// plate that does, so its pixels are compared only once.
    fn serves(&mut self, plate: &Arc<BackgroundPlate>) -> bool {
        if self.digest != plate.digest() {
            return false;
        }
        let asked = Arc::downgrade(plate);
        if self.plates.iter().any(|known| known.ptr_eq(&asked)) {
            return true;
        }
        // A digest can collide, and another Theme's picture must never show.
        let same = self
            .plates
            .iter()
            .find_map(Weak::upgrade)
            .is_some_and(|known| known.rgba() == plate.rgba());
        if same {
            self.plates.retain(|known| known.strong_count() > 0);
            self.plates.push(asked);
        }
        same
    }
}

#[derive(Default)]
struct PlateImages {
    entries: Vec<Entry>,
    /// Conversions started so far.
    started: u64,
}

impl Global for PlateImages {}

/// The plate's image, or `None` while it is still being made. The first
/// request starts the conversion, and every window repaints when it is done.
pub fn plate_image(plate: &Arc<BackgroundPlate>, cx: &mut App) -> Option<Arc<RenderImage>> {
    let images = cx.default_global::<PlateImages>();
    let known = images
        .entries
        .iter_mut()
        .find_map(|entry| entry.serves(plate).then(|| entry.image.clone()));
    if let Some(image) = known {
        return image;
    }
    images.started += 1;
    let serial = images.started;

    let source = Arc::clone(plate);
    let convert = cx.spawn(async move |cx| {
        let image = cx
            .background_spawn(async move { render_image(&source) })
            .await;
        cx.update(|cx| {
            let images = cx.default_global::<PlateImages>();
            if let Some(entry) = images
                .entries
                .iter_mut()
                .find(|entry| entry.serial == serial)
            {
                entry.image = image;
                cx.refresh_windows();
            }
        });
    });

    let images = cx.default_global::<PlateImages>();
    let (live, dead): (Vec<_>, Vec<_>) = std::mem::take(&mut images.entries)
        .into_iter()
        .partition(Entry::is_live);
    images.entries = live;
    images.entries.push(Entry {
        serial,
        digest: plate.digest(),
        plates: vec![Arc::downgrade(plate)],
        image: None,
        _convert: convert,
    });
    for image in dead.into_iter().filter_map(|entry| entry.image) {
        // Deferred: a window that is painting now cannot release its atlas.
        cx.defer(move |cx| cx.drop_image(image, None));
    }
    None
}

/// How many conversions have started, and how many images are tracked.
#[cfg(test)]
pub(crate) fn conversions_and_held(cx: &mut App) -> (u64, usize) {
    let images = cx.default_global::<PlateImages>();
    (images.started, images.entries.len())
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
