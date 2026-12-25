//! The named colors an operator can choose without mixing one. Only those that
//! read well where they are used are offered (Decision 322).

use crate::themes::findings::{ContrastLevel, contrast_ratio};
use crate::themes::model::Rgb;

/// The most colors offered at once, so that they are seen together.
pub const MAXIMUM_SUGGESTIONS: usize = 8;

/// One color by the name an operator knows it by.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Suggestion {
    pub name: &'static str,
    pub color: Rgb,
}

const fn named(name: &'static str, r: u8, g: u8, b: u8) -> Suggestion {
    Suggestion {
        name,
        color: Rgb { r, g, b },
    }
}

/// Every color offered for text, the light ones first.
pub const TEXT_SUGGESTIONS: [Suggestion; 16] = [
    named("Gold", 0xf4, 0xd9, 0x90),
    named("Cream", 0xfb, 0xf8, 0xf0),
    named("White", 0xff, 0xff, 0xff),
    named("Yellow", 0xff, 0xe4, 0x5c),
    named("Sky", 0x9f, 0xd0, 0xf0),
    named("Green", 0xa8, 0xdc, 0xb0),
    named("Rose", 0xf2, 0xb4, 0xc4),
    named("Violet", 0xcd, 0xb8, 0xee),
    named("Black", 0x00, 0x00, 0x00),
    named("Ink", 0x1c, 0x1a, 0x17),
    named("Navy", 0x10, 0x25, 0x4a),
    named("Forest", 0x12, 0x34, 0x1d),
    named("Maroon", 0x4a, 0x10, 0x19),
    named("Plum", 0x32, 0x10, 0x48),
    named("Brown", 0x34, 0x20, 0x0a),
    named("Slate", 0x23, 0x2c, 0x38),
];

/// Every color offered for a background, the dark ones first.
const BACKGROUND_SUGGESTIONS: [Suggestion; 12] = [
    named("Black", 0x00, 0x00, 0x00),
    named("Charcoal", 0x14, 0x14, 0x14),
    named("Navy", 0x0b, 0x17, 0x30),
    named("Forest", 0x0c, 0x22, 0x16),
    named("Wine", 0x2a, 0x0c, 0x12),
    named("Plum", 0x1c, 0x0d, 0x2b),
    named("Brown", 0x22, 0x15, 0x08),
    named("Slate", 0x17, 0x20, 0x2b),
    named("White", 0xff, 0xff, 0xff),
    named("Cream", 0xfb, 0xf8, 0xf0),
    named("Mist", 0xe8, 0xf0, 0xfb),
    named("Mint", 0xe9, 0xf5, 0xea),
];

/// The text colors to offer. `ratio` is the contrast a color would have with
/// what is behind the text, or `None` where that is not known.
pub fn suggested_text_colors(ratio: impl Fn(Rgb) -> Option<f64>) -> Vec<Suggestion> {
    TEXT_SUGGESTIONS
        .into_iter()
        .filter(|one| ratio(one.color).is_some_and(reads_well))
        .take(MAXIMUM_SUGGESTIONS)
        .collect()
}

/// The background colors that every one of `inks` reads well on.
pub fn suggested_backgrounds(inks: &[Rgb]) -> Vec<Suggestion> {
    BACKGROUND_SUGGESTIONS
        .into_iter()
        .filter(|one| {
            inks.iter()
                .all(|&ink| reads_well(contrast_ratio(ink, one.color)))
        })
        .take(MAXIMUM_SUGGESTIONS)
        .collect()
}

fn reads_well(ratio: f64) -> bool {
    ContrastLevel::of(ratio) == ContrastLevel::Good
}
