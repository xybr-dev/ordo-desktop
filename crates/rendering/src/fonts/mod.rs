//! The faces the congregation-slide renderer draws with.
//!
//! Atkinson Hyperlegible Next and EB Garamond are bundled for primary text,
//! with Noto Sans as the missing-glyph fallback. Arial Black is drawn only
//! from bytes the caller passes in as [`InstalledFaces`]. This crate reads no
//! file and asks the system for no font; `tests/fonts.rs` checks that.

mod installed;

#[cfg(any(test, feature = "test-support"))]
pub use installed::renamed_primary;
pub use installed::{InstalledFaceError, InstalledFaces, MAXIMUM_FACE_BYTES};

pub const ATKINSON_HYPERLEGIBLE_NEXT: &[u8] = include_bytes!(
    "../../../../assets/fonts/atkinson-hyperlegible-next/AtkinsonHyperlegibleNext[wght].ttf"
);
pub const NOTO_SANS: &[u8] =
    include_bytes!("../../../../assets/fonts/noto-sans/NotoSans[wdth,wght].ttf");

pub const EB_GARAMOND: &[u8] =
    include_bytes!("../../../../assets/fonts/eb-garamond/EBGaramond[wght].ttf");
pub const EB_GARAMOND_ITALIC: &[u8] =
    include_bytes!("../../../../assets/fonts/eb-garamond/EBGaramond-Italic[wght].ttf");

/// The only faces the canonical path can draw.
#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub enum CanonicalFont {
    /// Atkinson Hyperlegible Next.
    Primary,
    /// Noto Sans, the missing-glyph fallback.
    Fallback,
    EbGaramond,
    EbGaramondItalic,
    /// Installed on the PC, so its bytes come from [`InstalledFaces`].
    ArialBlack,
}

impl CanonicalFont {
    /// The bundled bytes for this face; `None` for an installed face.
    pub fn bytes(self) -> Option<&'static [u8]> {
        match self {
            Self::Primary => Some(ATKINSON_HYPERLEGIBLE_NEXT),
            Self::Fallback => Some(NOTO_SANS),
            Self::EbGaramond => Some(EB_GARAMOND),
            Self::EbGaramondItalic => Some(EB_GARAMOND_ITALIC),
            Self::ArialBlack => None,
        }
    }
}

/// The bundled face that renders `character` in Atkinson text: the primary face
/// when it carries the glyph, otherwise the Noto fallback — even when Noto also
/// lacks it, so shaping never consults an installed font.
pub fn resolve_font_for(character: char) -> CanonicalFont {
    if contains_glyph(ATKINSON_HYPERLEGIBLE_NEXT, character) {
        CanonicalFont::Primary
    } else {
        CanonicalFont::Fallback
    }
}

fn contains_glyph(font: &[u8], character: char) -> bool {
    ttf_parser::Face::parse(font, 0)
        .ok()
        .and_then(|face| face.glyph_index(character))
        .is_some()
}
