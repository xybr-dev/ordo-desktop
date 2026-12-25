//! Themes: what a slide looks like, and which Theme may change.
//!
//! A [`Theme`] owns typography per text role, colors, background, layout, safe
//! area and revision identity. Every value is validated on construction, and
//! [`ordo_black`] is the built-in Theme no operation can change (Decision 22).

pub mod changes;
pub mod findings;
pub mod groups;
pub mod interface;
pub mod mixing;
pub mod model;
pub mod ordo_black;
pub mod suggestions;

pub use changes::{ThemeDifference, ThemePart, summarize_theme_changes, theme_differences};
pub use findings::{
    ContrastLevel, DegradedCause, Severity, TextContrast, ThemeFinding, contrast_ratio,
    distinct_findings, image_findings,
};
pub use groups::{GroupChange, GroupError, GroupStyle, TextGroup};
pub use interface::{
    EmptyImageError, PercentError, RgbError, RoleStyleError, SafeAreaError, SettingsError, Theme,
    ThemeError,
};
pub use mixing::Hsv;
pub use model::{
    Alignment, Background, FocalPoint, Ink, Layout, LetterCase, Lettering, LineSpacing,
    MAXIMUM_CITATION_SIZE, MAXIMUM_META_SIZE, MAXIMUM_RUNGS, MAXIMUM_SONG_TITLE_SIZE,
    MAXIMUM_WEIGHT, MINIMUM_BODY_HEIGHT, MINIMUM_BODY_WIDTH, MINIMUM_UNPAGINATED_SIZE,
    MINIMUM_WEIGHT, Overlay, Rgb, RoleStyle, RoleStyles, SafeArea, TextColors, TextRole,
    ThemeSettings, Typeface, VerticalPlacement,
};
pub use ordo_black::ordo_black;
pub use suggestions::{
    MAXIMUM_SUGGESTIONS, Suggestion, TEXT_SUGGESTIONS, suggested_backgrounds, suggested_text_colors,
};

#[cfg(test)]
mod tests;
