//! Typography per text role, and the whole set of Theme settings.

use crate::pagination::{MAXIMUM_SIZE, MINIMUM_SIZE};
use crate::themes::interface::{RoleStyleError, SettingsError};
use crate::themes::model::{
    Background, Layout, LetterCase, Lettering, LineSpacing, SafeArea, TextColors, Typeface,
};

/// Most rungs one size ladder may hold; each rung can cost one more layout
/// pass per slide, and the approved ladders have four.
pub const MAXIMUM_RUNGS: usize = 8;
/// Smallest title, song title, subtitle, or meta size; smaller text cannot be
/// read from the pews.
pub const MINIMUM_UNPAGINATED_SIZE: u32 = 24;
/// Largest meta or label size. Both are header and footer text, and a slide
/// whose chrome exceeds the safe area cannot be composed.
pub const MAXIMUM_META_SIZE: u32 = 100;
/// Largest citation size, held down because a reference is chrome too. The
/// largest size in the parish decks' layout is 152.
pub const MAXIMUM_CITATION_SIZE: u32 = 160;
/// Largest song title size, held down for the same reason as
/// [`MAXIMUM_META_SIZE`]: the title is footer text.
pub const MAXIMUM_SONG_TITLE_SIZE: u32 = 150;

/// A kind of text a slide shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextRole {
    Lyrics,
    Response,
    Psalm,
    ReadingPassage,
    GeneralText,
    Title,
    SongTitle,
    Subtitle,
    Meta,
    /// Headers and kickers.
    Label,
    /// A reading's reference.
    Citation,
}

impl TextRole {
    pub const ALL: [Self; 11] = [
        Self::Lyrics,
        Self::Response,
        Self::Psalm,
        Self::ReadingPassage,
        Self::GeneralText,
        Self::Title,
        Self::SongTitle,
        Self::Subtitle,
        Self::Meta,
        Self::Label,
        Self::Citation,
    ];

    /// The smallest and largest size a Theme may give this role.
    pub(in crate::themes) fn size_limits(self) -> (u32, u32) {
        let minimum = if self.is_paginated() {
            MINIMUM_SIZE
        } else {
            MINIMUM_UNPAGINATED_SIZE
        };
        let maximum = match self {
            Self::Meta | Self::Label => MAXIMUM_META_SIZE,
            Self::Citation => MAXIMUM_CITATION_SIZE,
            Self::SongTitle => MAXIMUM_SONG_TITLE_SIZE,
            _ => MAXIMUM_SIZE,
        };
        (minimum, maximum)
    }

    /// Whether pagination sizes this role, which holds its ladder at or above
    /// [`MINIMUM_SIZE`].
    fn is_paginated(self) -> bool {
        matches!(
            self,
            Self::Lyrics | Self::Response | Self::Psalm | Self::ReadingPassage | Self::GeneralText
        )
    }
}

/// The size ladder and lettering of one role.
///
/// The first size is preferred and the last is the minimum. The ladder is
/// non-empty, strictly descending, and has no zero. The face has the weight,
/// and an italic only when it has one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleStyle {
    pub(in crate::themes) sizes: Vec<u32>,
    pub(in crate::themes) lettering: Lettering,
}

impl RoleStyle {
    pub fn new(sizes: Vec<u32>, lettering: Lettering) -> Result<Self, RoleStyleError> {
        if sizes.is_empty() {
            return Err(RoleStyleError::EmptySizes);
        }
        if sizes.len() > MAXIMUM_RUNGS {
            return Err(RoleStyleError::TooManySizes { count: sizes.len() });
        }
        if sizes.contains(&0) {
            return Err(RoleStyleError::ZeroSize);
        }
        if let Some(&size) = sizes.iter().find(|&&size| size > MAXIMUM_SIZE) {
            return Err(RoleStyleError::SizeAboveMaximum { size });
        }
        for (&earlier, &later) in sizes.iter().zip(sizes.iter().skip(1)) {
            if later >= earlier {
                return Err(RoleStyleError::SizesNotDescending { earlier, later });
            }
        }
        let Lettering {
            typeface,
            italic,
            weight,
            ..
        } = lettering;
        let (lightest, heaviest) = typeface.weights();
        if !(lightest..=heaviest).contains(&weight) {
            return Err(RoleStyleError::WeightOutOfRange { typeface, weight });
        }
        if italic && !typeface.has_italic() {
            return Err(RoleStyleError::ItalicUnavailable { typeface });
        }
        Ok(Self { sizes, lettering })
    }

    pub fn sizes(&self) -> &[u32] {
        &self.sizes
    }

    pub fn lettering(&self) -> Lettering {
        self.lettering
    }

    pub fn typeface(&self) -> Typeface {
        self.lettering.typeface
    }

    pub fn italic(&self) -> bool {
        self.lettering.italic
    }

    pub fn letter_case(&self) -> LetterCase {
        self.lettering.letter_case
    }

    pub fn weight(&self) -> u16 {
        self.lettering.weight
    }

    pub fn spacing(&self) -> LineSpacing {
        self.lettering.spacing
    }
}

/// Exactly one style for every [`TextRole`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleStyles {
    pub lyrics: RoleStyle,
    pub response: RoleStyle,
    pub psalm: RoleStyle,
    pub reading_passage: RoleStyle,
    pub general_text: RoleStyle,
    pub title: RoleStyle,
    pub song_title: RoleStyle,
    pub subtitle: RoleStyle,
    pub meta: RoleStyle,
    pub label: RoleStyle,
    pub citation: RoleStyle,
}

impl RoleStyles {
    fn get(&self, role: TextRole) -> &RoleStyle {
        match role {
            TextRole::Lyrics => &self.lyrics,
            TextRole::Response => &self.response,
            TextRole::Psalm => &self.psalm,
            TextRole::ReadingPassage => &self.reading_passage,
            TextRole::GeneralText => &self.general_text,
            TextRole::Title => &self.title,
            TextRole::SongTitle => &self.song_title,
            TextRole::Subtitle => &self.subtitle,
            TextRole::Meta => &self.meta,
            TextRole::Label => &self.label,
            TextRole::Citation => &self.citation,
        }
    }
}

/// Everything that decides how a slide looks under one Theme.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThemeSettings {
    pub(in crate::themes) roles: RoleStyles,
    pub(in crate::themes) colors: TextColors,
    pub(in crate::themes) background: Background,
    pub(in crate::themes) layout: Layout,
    pub(in crate::themes) safe_area: SafeArea,
}

impl ThemeSettings {
    pub fn new(
        roles: RoleStyles,
        colors: TextColors,
        background: Background,
        layout: Layout,
        safe_area: SafeArea,
    ) -> Result<Self, SettingsError> {
        for role in TextRole::ALL.into_iter().filter(|role| role.is_paginated()) {
            let below = roles
                .get(role)
                .sizes
                .iter()
                .find(|&&size| size < MINIMUM_SIZE);
            if let Some(&size) = below {
                return Err(SettingsError::SizeBelowMinimum { role, size });
            }
        }
        for role in TextRole::ALL
            .into_iter()
            .filter(|role| !role.is_paginated())
        {
            let sizes = &roles.get(role).sizes;
            if let Some(&size) = sizes.iter().find(|&&size| size < MINIMUM_UNPAGINATED_SIZE) {
                return Err(SettingsError::SizeBelowReadableMinimum { role, size });
            }
            let (_, maximum) = role.size_limits();
            if let Some(&size) = sizes.iter().find(|&&size| size > maximum) {
                return Err(SettingsError::SizeAboveRoleMaximum {
                    role,
                    size,
                    maximum,
                });
            }
        }
        Ok(Self {
            roles,
            colors,
            background,
            layout,
            safe_area,
        })
    }

    pub fn style(&self, role: TextRole) -> &RoleStyle {
        self.roles.get(role)
    }

    /// The color of body and title text.
    pub fn text(&self) -> crate::themes::model::Rgb {
        self.colors.text
    }

    pub fn colors(&self) -> TextColors {
        self.colors
    }

    pub fn background(&self) -> &Background {
        &self.background
    }

    /// The same settings over another background. Any background is valid with
    /// any other setting.
    pub fn with_background(&self, background: Background) -> Self {
        Self {
            background,
            ..self.clone()
        }
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn safe_area(&self) -> SafeArea {
        self.safe_area
    }
}
