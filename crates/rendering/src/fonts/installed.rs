//! Faces the caller read from the PC, checked before anything is shaped with them.

use std::fmt;
use std::sync::Arc;

use crate::background::fnv1a64;
use crate::fonts::CanonicalFont;

/// Largest face file accepted; Arial Black is under 200 KiB, and a frame keeps
/// these bytes alive for as long as it lives.
pub const MAXIMUM_FACE_BYTES: usize = 8 * 1024 * 1024;

/// The family name the installed face must carry.
const ARIAL_BLACK_FAMILY: &str = "Arial Black";
/// Punctuation a slide cannot do without.
const PUNCTUATION: &str = ".,:;!?'\"()-";

/// The installed faces a slide may be shaped with. The default holds none.
/// Cloning shares the bytes.
#[derive(Clone, Default, Eq, PartialEq)]
pub struct InstalledFaces {
    arial_black: Option<FaceBytes>,
}

#[derive(Clone)]
struct FaceBytes {
    bytes: Arc<[u8]>,
    digest: u64,
}

impl PartialEq for FaceBytes {
    fn eq(&self, other: &Self) -> bool {
        // A digest collision between two installed versions of one face is
        // not worth comparing megabytes on every frame comparison.
        Arc::ptr_eq(&self.bytes, &other.bytes)
            || (self.digest == other.digest && self.bytes.len() == other.bytes.len())
    }
}

impl Eq for FaceBytes {}

impl InstalledFaces {
    /// Accept the bytes of an installed Arial Black.
    pub fn with_arial_black(bytes: Arc<[u8]>) -> Result<Self, InstalledFaceError> {
        check(&bytes, ARIAL_BLACK_FAMILY)?;
        let digest = fnv1a64(&bytes);
        Ok(Self {
            arial_black: Some(FaceBytes { bytes, digest }),
        })
    }

    pub fn has_arial_black(&self) -> bool {
        self.arial_black.is_some()
    }

    /// The bytes of `font`, bundled or installed.
    pub fn bytes(&self, font: CanonicalFont) -> Option<&[u8]> {
        match font {
            CanonicalFont::ArialBlack => self.arial_black.as_ref().map(|face| &*face.bytes),
            bundled => bundled.bytes(),
        }
    }

    pub(crate) fn arial_black_digest(&self) -> Option<u64> {
        self.arial_black.as_ref().map(|face| face.digest)
    }
}

impl fmt::Debug for InstalledFaces {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.arial_black_digest() {
            Some(digest) => write!(f, "InstalledFaces(arial-black {digest:016x})"),
            None => f.write_str("InstalledFaces(none)"),
        }
    }
}

/// Why bytes are not a usable installed face.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstalledFaceError {
    TooLarge { bytes: usize },
    Unreadable,
    WrongFamily,
    MissingGlyph { character: char },
    EmptyGlyph { character: char },
    NoUnitsPerEm,
}

impl fmt::Display for InstalledFaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { bytes } => write!(
                f,
                "the font file is {bytes} bytes, above the {MAXIMUM_FACE_BYTES} byte limit"
            ),
            Self::Unreadable => f.write_str("the font file cannot be read as a font"),
            Self::WrongFamily => f.write_str("the font file is not the expected family"),
            Self::MissingGlyph { character } => {
                write!(f, "the font has no glyph for {character:?}")
            }
            Self::EmptyGlyph { character } => {
                write!(f, "the font draws nothing for {character:?}")
            }
            Self::NoUnitsPerEm => f.write_str("the font has no units per em"),
        }
    }
}

impl std::error::Error for InstalledFaceError {}

fn check(bytes: &[u8], family: &str) -> Result<(), InstalledFaceError> {
    if bytes.len() > MAXIMUM_FACE_BYTES {
        return Err(InstalledFaceError::TooLarge { bytes: bytes.len() });
    }
    // The shaper and the rasterizer must both read it, not only the parser.
    let parsed = ttf_parser::Face::parse(bytes, 0).map_err(|_| InstalledFaceError::Unreadable)?;
    if rustybuzz::Face::from_slice(bytes, 0).is_none()
        || swash::FontRef::from_index(bytes, 0).is_none()
    {
        return Err(InstalledFaceError::Unreadable);
    }
    let named = parsed
        .names()
        .into_iter()
        .filter(|name| name.name_id == ttf_parser::name_id::FAMILY)
        .any(|name| name.to_string().as_deref() == Some(family));
    if !named {
        return Err(InstalledFaceError::WrongFamily);
    }
    if parsed.units_per_em() == 0 {
        return Err(InstalledFaceError::NoUnitsPerEm);
    }
    let required = ('A'..='Z').chain('0'..='9').chain(PUNCTUATION.chars());
    for character in required {
        let glyph = parsed
            .glyph_index(character)
            .ok_or(InstalledFaceError::MissingGlyph { character })?;
        // A damaged outline or metrics table would draw the slide blank or piled up.
        let inked = parsed
            .glyph_bounding_box(glyph)
            .is_some_and(|area| area.width() > 0 && area.height() > 0);
        if !inked || parsed.glyph_hor_advance(glyph).unwrap_or(0) == 0 {
            return Err(InstalledFaceError::EmptyGlyph { character });
        }
    }
    Ok(())
}

/// The bundled Atkinson bytes with `family` as their family name, so tests can
/// inject a face without reading an installed one. A new name table is
/// appended and the table directory pointed at it.
#[cfg(any(test, feature = "test-support"))]
pub fn renamed_primary(family: &str) -> Vec<u8> {
    let mut bytes = crate::fonts::ATKINSON_HYPERLEGIBLE_NEXT.to_vec();
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
    let text: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
    // Format 0, one record, strings at 18: Windows, Unicode BMP, US English,
    // family name, its length, offset 0.
    let header = [0u16, 1, 18, 3, 1, 0x0409, 1, text.len() as u16, 0];
    let offset = bytes.len() as u32;
    let length = (header.len() * 2 + text.len()) as u32;
    bytes.extend(header.iter().flat_map(|value| value.to_be_bytes()));
    bytes.extend(text);
    let record = bytes.windows(4).position(|tag| tag == b"name");
    if let Some(at) = record
        && let Some(slot) = bytes.get_mut(at + 8..at + 16)
    {
        slot[..4].copy_from_slice(&offset.to_be_bytes());
        slot[4..].copy_from_slice(&length.to_be_bytes());
    }
    bytes
}
