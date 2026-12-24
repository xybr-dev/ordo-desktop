//! Combining marks that extend their base character.
//!
//! Pagination and shaping share these ranges so a cut or a word wrap never
//! separates a mark from the character it modifies.

/// Whether `character` is a combining mark that extends its base character.
///
/// Covers the combining-mark blocks the canonical shaper clusters:
/// diacritical marks, extensions, supplement, symbols, and half marks.
pub fn is_combining_mark(character: char) -> bool {
    matches!(
        character as u32,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE20..=0xFE2F
    )
}
