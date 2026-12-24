//! The content of a General Presentation entry.

use crate::identity::PresentationSlideId;
use crate::presentation::ContentHash;
use crate::reusable_content::error::ReusableContentError;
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
        image: Option<ContentHash>,
        header: Option<String>,
        caption: Option<String>,
        /// Never projected.
        description: Option<String>,
    },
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
/// Inside an entry a purpose is not blank, every auto-play time is at least one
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

    /// The content as an entry keeps it, or why no entry can hold it.
    pub(super) fn checked(mut self) -> Result<Self, ReusableContentError> {
        self.purpose = self.purpose.filter(|purpose| !purpose.trim().is_empty());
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
