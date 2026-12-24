//! How a role's text is lettered and colored.

use std::borrow::Cow;

use crate::themes::model::{Rgb, TextRole};

/// Lightest weight the Atkinson Hyperlegible Next file has.
pub const MINIMUM_WEIGHT: u16 = 200;
/// Heaviest weight the Atkinson Hyperlegible Next file has.
pub const MAXIMUM_WEIGHT: u16 = 800;
/// Lightest weight the EB Garamond files have.
const GARAMOND_MINIMUM_WEIGHT: u16 = 400;
/// Arial Black is one face, and this is its weight.
const ARIAL_BLACK_WEIGHT: u16 = 900;

/// A typeface a Theme may choose.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Typeface {
    /// Bundled with Ordo.
    #[default]
    AtkinsonHyperlegibleNext,
    /// Bundled with Ordo.
    EbGaramond,
    /// Installed on the PC; Ordo does not ship it (Decision 317).
    ArialBlack,
}

impl Typeface {
    /// The lightest and heaviest weight the face has.
    pub const fn weights(self) -> (u16, u16) {
        match self {
            Self::AtkinsonHyperlegibleNext => (MINIMUM_WEIGHT, MAXIMUM_WEIGHT),
            Self::EbGaramond => (GARAMOND_MINIMUM_WEIGHT, MAXIMUM_WEIGHT),
            Self::ArialBlack => (ARIAL_BLACK_WEIGHT, ARIAL_BLACK_WEIGHT),
        }
    }

    /// Whether an italic form of the face can be drawn.
    pub const fn has_italic(self) -> bool {
        matches!(self, Self::EbGaramond)
    }
}

/// Whether text is drawn as typed or in capitals. The stored text never changes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LetterCase {
    #[default]
    AsTyped,
    Capitals,
}

impl LetterCase {
    /// The text as a slide draws it. Its byte length may differ from the input.
    pub fn apply(self, text: &str) -> Cow<'_, str> {
        match self {
            Self::AsTyped => Cow::Borrowed(text),
            Self::Capitals => Cow::Owned(text.to_uppercase()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LineSpacing {
    Tight,
    #[default]
    Normal,
    Loose,
}

/// Everything about a role's text but its size and color. Any of these can
/// change where lines break.
///
/// Only `RoleStyle::new` checks that the face has the weight and the italic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lettering {
    pub typeface: Typeface,
    pub italic: bool,
    pub letter_case: LetterCase,
    pub weight: u16,
    pub spacing: LineSpacing,
}

impl Lettering {
    /// Upright Atkinson Hyperlegible Next, as typed, at normal line spacing.
    pub const fn atkinson(weight: u16) -> Self {
        Self {
            typeface: Typeface::AtkinsonHyperlegibleNext,
            italic: false,
            letter_case: LetterCase::AsTyped,
            weight,
            spacing: LineSpacing::Normal,
        }
    }
}

/// Which of a Theme's three text colors a role is drawn in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ink {
    Text,
    Accent,
    Muted,
}

/// A Theme's text colors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextColors {
    pub text: Rgb,
    pub accent: Rgb,
    pub muted: Rgb,
}

impl TextColors {
    /// One color for every ink.
    pub const fn uniform(color: Rgb) -> Self {
        Self {
            text: color,
            accent: color,
            muted: color,
        }
    }

    pub fn of(self, ink: Ink) -> Rgb {
        match ink {
            Ink::Text => self.text,
            Ink::Accent => self.accent,
            Ink::Muted => self.muted,
        }
    }
}

impl TextRole {
    /// The color this role is drawn in (Decision 317).
    pub fn ink(self) -> Ink {
        match self {
            Self::Label => Ink::Accent,
            Self::Subtitle | Self::Meta => Ink::Muted,
            Self::Lyrics
            | Self::Response
            | Self::Psalm
            | Self::ReadingPassage
            | Self::GeneralText
            | Self::Title
            | Self::SongTitle
            | Self::Citation => Ink::Text,
        }
    }
}
