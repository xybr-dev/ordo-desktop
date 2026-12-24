//! The content of a Song item.

use crate::identity::{ArrangementId, RevisionId};
use crate::mass_planning::plans::MassPlanError;
use crate::reusable_content::unless_blank;
use crate::song_library::{Arrangement, ArrangementLyrics};

/// The Cue that names the Song before it is sung.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Identification {
    /// Whether it is presented.
    pub shown: bool,
    /// The title for this Mass; `None` shows the Song's own.
    pub title: Option<String>,
    /// The credits for this Mass; `None` shows the Song's own.
    pub credits: Option<String>,
}

impl Default for Identification {
    fn default() -> Self {
        Self {
            shown: true,
            title: None,
            credits: None,
        }
    }
}

/// An item's own copy of an Arrangement, for one Mass.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SongCopy {
    /// The Arrangement revision it was made from.
    pub base: RevisionId,
    /// Sections with their text and slide breaks, and the Sequence. Occurrences
    /// of one section share its text.
    pub lyrics: ArrangementLyrics,
}

/// The Song an item presents.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChosenSong {
    /// The Arrangement. A copy still counts as a use of it.
    pub arrangement: ArrangementId,
    /// The item's own copy, when it has been changed for this Mass.
    pub copy: Option<SongCopy>,
}

/// What a Song item holds.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SongContent {
    /// The liturgical moment, when it comes from a Song slot.
    pub moment: Option<String>,
    /// The identification Cue.
    pub identification: Identification,
    /// The Song, or none chosen yet.
    pub song: Option<ChosenSong>,
}

impl SongContent {
    /// The content without blank texts, or why a copy breaks the rules of its
    /// Arrangement.
    pub(super) fn checked(mut self) -> Result<Self, MassPlanError> {
        self.identification.title = unless_blank(self.identification.title);
        self.identification.credits = unless_blank(self.identification.credits);
        if let Some(ChosenSong {
            arrangement,
            copy: Some(copy),
        }) = &self.song
        {
            Arrangement::check_copy(*arrangement, &copy.lyrics).map_err(MassPlanError::SongCopy)?;
        }
        Ok(self)
    }

    /// The copy, when there is one.
    pub(in crate::mass_planning) fn copy(&self) -> Option<&SongCopy> {
        self.song.as_ref()?.copy.as_ref()
    }
}
