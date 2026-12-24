//! The values a Theme is made of. Each one is valid by construction.

mod background;
mod colors;
mod layout;
mod settings;

pub use background::{Background, FocalPoint, Overlay};
pub use colors::Rgb;
pub use layout::{
    Alignment, Layout, MINIMUM_BODY_HEIGHT, MINIMUM_BODY_WIDTH, SafeArea, VerticalPlacement,
};
pub use settings::{
    LineSpacing, MAXIMUM_RUNGS, MAXIMUM_WEIGHT, MINIMUM_WEIGHT, RoleStyle, RoleStyles, TextRole,
    ThemeSettings,
};
