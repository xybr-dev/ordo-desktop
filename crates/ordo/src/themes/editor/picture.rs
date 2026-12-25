//! Reading a picture the operator chose. It does file and decoding work, so it
//! is called off the GPUI thread.

use std::{
    io::Cursor,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use domain::identity::{EntityId, ManagedAssetId};
use image::{ImageFormat, ImageReader};
use rendering::MAXIMUM_IMAGE_PIXELS;
use storage::AssetUpload;

use crate::themes::runtime::decode_within;

/// Largest picture file taken: it is held in memory while edited, and copied
/// into the parish database and every backup of it.
pub(super) const MAXIMUM_PICTURE_BYTES: u64 = 40 * 1024 * 1024;

/// A picture chosen and not saved yet. No two are equal.
pub(super) struct PickedFile {
    /// Stands for the picture in the staged settings until storage gives the
    /// saved one its own identity.
    pub(super) asset: ManagedAssetId,
    pub(super) name: String,
    media_type: &'static str,
    pub(super) bytes: Vec<u8>,
}

impl PartialEq for PickedFile {
    fn eq(&self, other: &Self) -> bool {
        self.asset == other.asset
    }
}

impl PickedFile {
    pub(super) fn upload(&self) -> AssetUpload {
        AssetUpload {
            bytes: self.bytes.clone(),
            media_type: self.media_type.to_owned(),
        }
    }
}

/// Why a chosen file is not taken.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Refusal {
    Unreadable,
    NotAPicture,
    TooLarge,
    Damaged,
}

impl Refusal {
    /// What the operator is told about the file `name`.
    pub(super) fn message(self, name: &str) -> String {
        match self {
            Self::Unreadable => format!("Couldn\u{2019}t read {name}."),
            Self::NotAPicture => format!("{name} isn\u{2019}t a PNG or JPEG picture."),
            Self::TooLarge => format!(
                "{name} is too large. Use a picture of at most 7680 \u{d7} 4320 pixels and 40 MB."
            ),
            Self::Damaged => format!("{name} is damaged or cut short."),
        }
    }
}

pub(super) fn read(path: &Path) -> Result<PickedFile, Refusal> {
    let size = std::fs::metadata(path)
        .map_err(|_| Refusal::Unreadable)?
        .len();
    if size > MAXIMUM_PICTURE_BYTES {
        return Err(Refusal::TooLarge);
    }
    let bytes = std::fs::read(path).map_err(|_| Refusal::Unreadable)?;
    let media_type = match image::guess_format(&bytes) {
        Ok(ImageFormat::Png) => "image/png",
        Ok(ImageFormat::Jpeg) => "image/jpeg",
        _ => return Err(Refusal::NotAPicture),
    };
    let (width, height) = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|_| Refusal::Damaged)?
        .into_dimensions()
        .map_err(|_| Refusal::Damaged)?;
    if u64::from(width) * u64::from(height) > MAXIMUM_IMAGE_PIXELS {
        return Err(Refusal::TooLarge);
    }
    // Decoded here so that a damaged file is refused before it is staged.
    decode_within(&bytes, MAXIMUM_IMAGE_PIXELS).map_err(|_| Refusal::Damaged)?;
    Ok(PickedFile {
        asset: placeholder(),
        name: file_name(path),
        media_type,
        bytes,
    })
}

pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// A new identity for each picture, so that choosing another is a change.
fn placeholder() -> ManagedAssetId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&NEXT.fetch_add(1, Ordering::Relaxed).to_be_bytes());
    ManagedAssetId::from_entity(EntityId::from_random_bytes(bytes))
}
