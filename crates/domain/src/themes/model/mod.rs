//! The values a Theme is made of. Each one is valid by construction.

mod background;
mod colors;
mod layout;
mod lettering;
mod settings;

pub use background::{Background, FocalPoint, Overlay};
pub use colors::Rgb;
pub use layout::{
    Alignment, Layout, MINIMUM_BODY_HEIGHT, MINIMUM_BODY_WIDTH, SafeArea, VerticalPlacement,
};
pub use lettering::{
    Ink, LetterCase, Lettering, LineSpacing, MAXIMUM_WEIGHT, MINIMUM_WEIGHT, TextColors, Typeface,
};
pub use settings::{
    MAXIMUM_CITATION_SIZE, MAXIMUM_META_SIZE, MAXIMUM_RUNGS, MAXIMUM_SONG_TITLE_SIZE,
    MINIMUM_UNPAGINATED_SIZE, RoleStyle, RoleStyles, TextRole, ThemeSettings,
};
