//! The four groups of text the Theme Editor changes together (Decision 322).
//!
//! A group shows the values of its main kind. A change writes every kind of the
//! group, save that a letter case is for titles and not labels, and leaves every
//! other kind exactly as it was. Sizes are computed from
//! Ordo Black's each time, so repeated changes do not drift.
//!
//! **Sizes.** Each kind keeps the proportion it has to the main kind in Ordo
//! Black, held inside its own limits. In the two groups with a largest and a
//! smallest size, the sizes between the two are spaced, in proportion, as Ordo
//! Black's are: choosing Ordo Black's two sizes gives Ordo Black's ladder.

use std::fmt;

use crate::themes::interface::{RoleStyleError, SettingsError};
use crate::themes::model::{
    Layout, LetterCase, LineSpacing, RoleStyle, RoleStyles, TextColors, TextRole, ThemeSettings,
    Typeface,
};
use crate::themes::ordo_black::ordo_black;

/// Kinds of text whose typeface, case, weight and size change together.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextGroup {
    /// What the people say.
    ResponsesAndPsalm,
    /// What the people sing.
    Lyrics,
    /// Longer text.
    ReadingsAndOther,
    /// Titles, labels and references.
    TitlesAndLabels,
}

impl TextGroup {
    /// Every group, in the order the editor shows them.
    pub const ALL: [Self; 4] = [
        Self::ResponsesAndPsalm,
        Self::Lyrics,
        Self::ReadingsAndOther,
        Self::TitlesAndLabels,
    ];

    /// The kinds of text in the group, the main one first.
    pub const fn kinds(self) -> &'static [TextRole] {
        match self {
            Self::ResponsesAndPsalm => &[TextRole::Response, TextRole::Psalm],
            Self::Lyrics => &[TextRole::Lyrics],
            Self::ReadingsAndOther => &[TextRole::ReadingPassage, TextRole::GeneralText],
            Self::TitlesAndLabels => &[
                TextRole::Title,
                TextRole::SongTitle,
                TextRole::Subtitle,
                TextRole::Meta,
                TextRole::Label,
                TextRole::Citation,
            ],
        }
    }

    /// The kind whose values the group shows.
    pub const fn main(self) -> TextRole {
        match self {
            Self::ResponsesAndPsalm => TextRole::Response,
            Self::Lyrics => TextRole::Lyrics,
            Self::ReadingsAndOther => TextRole::ReadingPassage,
            Self::TitlesAndLabels => TextRole::Title,
        }
    }

    /// Whether the group has a largest and a smallest size, not one size.
    pub const fn has_size_range(self) -> bool {
        matches!(self, Self::ResponsesAndPsalm | Self::Lyrics)
    }
}

/// What a group shows: its main kind's values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GroupStyle {
    pub typeface: Typeface,
    pub letter_case: LetterCase,
    pub weight: u16,
    /// The preferred size.
    pub largest: u32,
    /// The size text is never made smaller than.
    pub smallest: u32,
}

/// One value set for a whole group.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroupChange {
    Typeface(Typeface),
    /// In titles and labels this sets the titles only; the other kinds keep
    /// theirs.
    LetterCase(LetterCase),
    Weight(u16),
    /// The main kind's sizes. A group with one size takes `largest`; a
    /// `smallest` above `largest` is held to it.
    Sizes {
        largest: u32,
        smallest: u32,
    },
}

/// Why a group change is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroupError {
    Style(RoleStyleError),
    Settings(SettingsError),
}

impl fmt::Display for GroupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Style(error) => error.fmt(f),
            Self::Settings(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for GroupError {}

impl ThemeSettings {
    /// The values `group` shows.
    pub fn group(&self, group: TextGroup) -> GroupStyle {
        let style = self.style(group.main());
        let lettering = style.lettering();
        let largest = style.sizes().first().copied().unwrap_or_default();
        GroupStyle {
            typeface: lettering.typeface,
            letter_case: lettering.letter_case,
            weight: lettering.weight,
            largest,
            smallest: style.sizes().last().copied().unwrap_or(largest),
        }
    }

    /// These settings with one value of `group` set for all its kinds.
    pub fn with_group(&self, group: TextGroup, change: GroupChange) -> Result<Self, GroupError> {
        let black = ordo_black();
        let mut roles = self.roles.clone();
        for &role in group.kinds() {
            let approved = black.settings().style(role);
            let held = roles.style_mut(role);
            let mut sizes = held.sizes().to_vec();
            let mut lettering = held.lettering();
            // Among titles and labels, only the titles take a chosen case.
            let takes_case = group != TextGroup::TitlesAndLabels
                || matches!(role, TextRole::Title | TextRole::SongTitle);
            match change {
                GroupChange::Typeface(typeface) if typeface != lettering.typeface => {
                    let (lightest, heaviest) = typeface.weights();
                    lettering.typeface = typeface;
                    lettering.weight = lettering.weight.clamp(lightest, heaviest);
                    lettering.italic =
                        typeface.has_italic() && (lettering.italic || approved.italic());
                }
                GroupChange::Typeface(_) => {}
                GroupChange::LetterCase(case) if takes_case => lettering.letter_case = case,
                GroupChange::LetterCase(_) => {}
                GroupChange::Weight(weight) => lettering.weight = weight,
                GroupChange::Sizes { largest, smallest } => {
                    let main = black.settings().style(group.main()).sizes();
                    let smallest = if group.has_size_range() {
                        smallest.min(largest)
                    } else {
                        largest
                    };
                    sizes = ladder(role, approved.sizes(), main, largest, smallest);
                }
            }
            *held = RoleStyle::new(sizes, lettering).map_err(GroupError::Style)?;
        }
        Self::new(
            roles,
            self.colors,
            self.background.clone(),
            self.layout,
            self.safe_area,
        )
        .map_err(GroupError::Settings)
    }

    /// The one line spacing of the Theme, as the lyrics have it.
    pub fn line_spacing(&self) -> LineSpacing {
        self.style(TextRole::Lyrics).spacing()
    }

    /// These settings with every kind of text at `spacing`.
    pub fn with_line_spacing(&self, spacing: LineSpacing) -> Self {
        let mut settings = self.clone();
        for role in TextRole::ALL {
            settings.roles.style_mut(role).lettering.spacing = spacing;
        }
        settings
    }

    /// The same settings with other text colors. Any colors are valid; a low
    /// contrast is a finding, not a refusal.
    pub fn with_colors(&self, colors: TextColors) -> Self {
        Self {
            colors,
            ..self.clone()
        }
    }

    /// The same settings with another layout. Any layout is valid with any
    /// other setting.
    pub fn with_layout(&self, layout: Layout) -> Self {
        Self {
            layout,
            ..self.clone()
        }
    }
}

impl RoleStyles {
    fn style_mut(&mut self, role: TextRole) -> &mut RoleStyle {
        match role {
            TextRole::Lyrics => &mut self.lyrics,
            TextRole::Response => &mut self.response,
            TextRole::Psalm => &mut self.psalm,
            TextRole::ReadingPassage => &mut self.reading_passage,
            TextRole::GeneralText => &mut self.general_text,
            TextRole::Title => &mut self.title,
            TextRole::SongTitle => &mut self.song_title,
            TextRole::Subtitle => &mut self.subtitle,
            TextRole::Meta => &mut self.meta,
            TextRole::Label => &mut self.label,
            TextRole::Citation => &mut self.citation,
        }
    }
}

/// `value * numerator / denominator`, to the nearest whole size.
fn scaled(value: u32, numerator: u32, denominator: u32) -> u32 {
    let denominator = u64::from(denominator.max(1));
    let product = u64::from(value) * u64::from(numerator);
    u32::try_from((product + denominator / 2) / denominator).unwrap_or(u32::MAX)
}

/// The sizes of `role` when the group's main kind runs from `largest` to
/// `smallest`. `approved` and `main` are Ordo Black's ladders of the two kinds.
fn ladder(role: TextRole, approved: &[u32], main: &[u32], largest: u32, smallest: u32) -> Vec<u32> {
    let ends = |sizes: &[u32]| {
        let first = sizes.first().copied().unwrap_or_default();
        (first, sizes.last().copied().unwrap_or(first))
    };
    let ((first, last), (main_first, main_last)) = (ends(approved), ends(main));
    let top = scaled(first, largest, main_first);
    // A one-size main kind has one size to keep proportion to.
    let ranged = main_first > main_last;
    let bottom = if ranged {
        scaled(last, smallest, main_last).min(top)
    } else {
        scaled(last, largest, main_first)
    };
    let (minimum, maximum) = role.size_limits();
    let mut sizes: Vec<u32> = approved
        .iter()
        .map(|&size| {
            let rung = if ranged && first > last {
                bottom + scaled(size - last, top - bottom, first - last)
            } else {
                scaled(size, largest, main_first)
            };
            rung.clamp(minimum, maximum)
        })
        .collect();
    // Only equal neighbors can follow from the steps above.
    sizes.dedup();
    sizes
}
