//! Typography per text role, and the whole set of Theme settings.

use crate::pagination::{MAXIMUM_SIZE, MINIMUM_SIZE};
use crate::themes::interface::{RoleStyleError, SettingsError};
use crate::themes::model::{Background, Layout, Rgb, SafeArea};

/// Most rungs one size ladder may hold; each rung can cost one more layout
/// pass per slide, and the approved ladders have four.
pub const MAXIMUM_RUNGS: usize = 8;
/// Lightest weight the bundled font has.
pub const MINIMUM_WEIGHT: u16 = 200;
/// Heaviest weight the bundled font has.
pub const MAXIMUM_WEIGHT: u16 = 800;
/// Smallest title, song title, subtitle, or meta size; smaller text cannot be
/// read from the pews.
pub const MINIMUM_UNPAGINATED_SIZE: u32 = 24;
/// Largest meta size. Meta is header and footer text, and a slide whose chrome
/// exceeds the safe area cannot be composed.
pub const MAXIMUM_META_SIZE: u32 = 100;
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
}

impl TextRole {
    pub const ALL: [Self; 9] = [
        Self::Lyrics,
        Self::Response,
        Self::Psalm,
        Self::ReadingPassage,
        Self::GeneralText,
        Self::Title,
        Self::SongTitle,
        Self::Subtitle,
        Self::Meta,
    ];

    /// Whether pagination sizes this role, which holds its ladder at or above
    /// [`MINIMUM_SIZE`].
    fn is_paginated(self) -> bool {
        matches!(
            self,
            Self::Lyrics | Self::Response | Self::Psalm | Self::ReadingPassage | Self::GeneralText
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineSpacing {
    Tight,
    Normal,
    Loose,
}

/// The size ladder, weight, and line spacing of one role.
///
/// The first size is preferred and the last is the minimum. The ladder is
/// non-empty, strictly descending, and has no zero.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleStyle {
    pub(in crate::themes) sizes: Vec<u32>,
    pub(in crate::themes) weight: u16,
    pub(in crate::themes) spacing: LineSpacing,
}

impl RoleStyle {
    pub fn new(sizes: Vec<u32>, weight: u16, spacing: LineSpacing) -> Result<Self, RoleStyleError> {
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
        if !(MINIMUM_WEIGHT..=MAXIMUM_WEIGHT).contains(&weight) {
            return Err(RoleStyleError::WeightOutOfRange { weight });
        }
        Ok(Self {
            sizes,
            weight,
            spacing,
        })
    }

    pub fn sizes(&self) -> &[u32] {
        &self.sizes
    }

    pub fn weight(&self) -> u16 {
        self.weight
    }

    pub fn spacing(&self) -> LineSpacing {
        self.spacing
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
        }
    }
}

/// Everything that decides how a slide looks under one Theme.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThemeSettings {
    pub(in crate::themes) roles: RoleStyles,
    pub(in crate::themes) text: Rgb,
    pub(in crate::themes) background: Background,
    pub(in crate::themes) layout: Layout,
    pub(in crate::themes) safe_area: SafeArea,
}

impl ThemeSettings {
    pub fn new(
        roles: RoleStyles,
        text: Rgb,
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
            let maximum = match role {
                TextRole::Meta => MAXIMUM_META_SIZE,
                TextRole::SongTitle => MAXIMUM_SONG_TITLE_SIZE,
                _ => continue,
            };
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
            text,
            background,
            layout,
            safe_area,
        })
    }

    pub fn style(&self, role: TextRole) -> &RoleStyle {
        self.roles.get(role)
    }

    pub fn text(&self) -> Rgb {
        self.text
    }

    pub fn background(&self) -> &Background {
        &self.background
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn safe_area(&self) -> SafeArea {
        self.safe_area
    }
}
