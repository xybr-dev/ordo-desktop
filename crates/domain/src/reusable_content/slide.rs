//! The content of a General Presentation entry.

use crate::identity::{ManagedAssetId, PresentationSlideId};
use crate::reusable_content::error::ReusableContentError;
use crate::reusable_content::general_presentation::PresentationFinding;
use crate::reusable_content::saved::first_repeat;

/// The auto-play time of a new entry, long enough to read a short notice
/// (Decision 258).
pub const DEFAULT_AUTO_PLAY_SECONDS: u32 = 8;

/// What one Slide shows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SlideContent {
    Text {
        header: Option<String>,
        /// May be blank while it is being written.
        body: String,
        footer: Option<String>,
    },
    Image {
        /// Missing while it is being chosen.
        image: Option<ManagedAssetId>,
        header: Option<String>,
        caption: Option<String>,
        /// Never projected.
        description: Option<String>,
    },
}

impl SlideContent {
    /// The same content with every blank optional text dropped.
    pub(crate) fn without_blanks(self) -> Self {
        match self {
            Self::Text {
                header,
                body,
                footer,
            } => Self::Text {
                header: unless_blank(header),
                body,
                footer: unless_blank(footer),
            },
            Self::Image {
                image,
                header,
                caption,
                description,
            } => Self::Image {
                image,
                header: unless_blank(header),
                caption: unless_blank(caption),
                description: unless_blank(description),
            },
        }
    }
}

/// The text, when there is something to read.
pub(crate) fn unless_blank(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.trim().is_empty())
}

/// One Slide of a General Presentation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PresentationSlide {
    pub id: PresentationSlideId,
    /// Its own auto-play time, when it differs from the entry's.
    pub auto_play_seconds: Option<u32>,
    pub content: SlideContent,
}

/// Everything a General Presentation entry's revision holds besides its name.
///
/// Inside an entry no optional text is blank, every auto-play time is at least one
/// second and Slide identities are unique.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PresentationContent {
    pub purpose: Option<String>,
    pub auto_play_seconds: u32,
    pub slides: Vec<PresentationSlide>,
}

impl Default for PresentationContent {
    /// The content of a new entry, with no Slide yet.
    fn default() -> Self {
        Self {
            purpose: None,
            auto_play_seconds: DEFAULT_AUTO_PLAY_SECONDS,
            slides: Vec::new(),
        }
    }
}

impl PresentationContent {
    /// The auto-play time that applies to `slide`: its own, or the entry's.
    pub fn auto_play_for(&self, slide: &PresentationSlide) -> u32 {
        slide.auto_play_seconds.unwrap_or(self.auto_play_seconds)
    }

    /// What is missing, in Slide order.
    pub fn findings(&self) -> Vec<PresentationFinding> {
        if self.slides.is_empty() {
            return vec![PresentationFinding::NoSlide];
        }
        self.slides
            .iter()
            .filter_map(|slide| match &slide.content {
                SlideContent::Text { body, .. } if body.trim().is_empty() => {
                    Some(PresentationFinding::BlankBody(slide.id))
                }
                SlideContent::Image { image: None, .. } => {
                    Some(PresentationFinding::NoImage(slide.id))
                }
                _ => None,
            })
            .collect()
    }

    /// The content as an entry keeps it, or why no entry can hold it.
    pub(crate) fn checked(mut self) -> Result<Self, ReusableContentError> {
        self.purpose = unless_blank(self.purpose);
        self.slides = self
            .slides
            .into_iter()
            .map(|slide| PresentationSlide {
                content: slide.content.without_blanks(),
                ..slide
            })
            .collect();
        if self.auto_play_seconds == 0
            || self
                .slides
                .iter()
                .any(|slide| slide.auto_play_seconds == Some(0))
        {
            return Err(ReusableContentError::ZeroAutoPlay);
        }
        if let Some(id) = first_repeat(self.slides.iter().map(|slide| slide.id)) {
            return Err(ReusableContentError::DuplicateSlide(id));
        }
        Ok(self)
    }
}
