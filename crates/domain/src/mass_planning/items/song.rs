//! The content of a Song item.

use std::collections::BTreeSet;

use crate::identity::{ArrangementId, EntityId, RevisionId};
use crate::mass_planning::plans::{Gap, MassPlanError, PlanField};
use crate::reusable_content::unless_blank;
use crate::song_library::{
    Arrangement, ArrangementLyrics, FindingKind, SongLibraryError, readiness,
};

/// The Cue that names the Song before it is sung.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Identification {
    /// Whether it is presented.
    pub shown: bool,
    /// The title for this Mass; `None` shows the Song's own. A Song written for
    /// this Mass has no other.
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
pub enum ChosenSong {
    /// An Arrangement of the Song Library.
    Library {
        /// The Arrangement. A copy still counts as a use of it.
        arrangement: ArrangementId,
        /// The item's own copy, when it has been changed for this Mass.
        copy: Option<SongCopy>,
    },
    /// Lyrics written for this Mass only, valid under an Arrangement's rules.
    /// The identification Cue holds the title and credits.
    Own(ArrangementLyrics),
}

impl ChosenSong {
    /// An Arrangement as the Library has it.
    pub fn library(arrangement: ArrangementId) -> Self {
        Self::Library {
            arrangement,
            copy: None,
        }
    }

    /// The Arrangement, also when the item has its own copy.
    pub fn arrangement(&self) -> Option<ArrangementId> {
        match self {
            Self::Library { arrangement, .. } => Some(*arrangement),
            Self::Own(_) => None,
        }
    }

    /// The sections and Sequence the item holds itself.
    pub fn lyrics(&self) -> Option<&ArrangementLyrics> {
        match self {
            Self::Library { copy, .. } => copy.as_ref().map(|copy| &copy.lyrics),
            Self::Own(lyrics) => Some(lyrics),
        }
    }

    fn check(&self) -> Result<(), SongLibraryError> {
        match self {
            Self::Library { copy: None, .. } => Ok(()),
            Self::Library {
                arrangement,
                copy: Some(copy),
            } => Arrangement::check_copy(*arrangement, &copy.lyrics),
            Self::Own(lyrics) => {
                // Any identity will do: the refusal below does not name it.
                let any = ArrangementId::from_entity(EntityId::from_random_bytes([0; 16]));
                Arrangement::check_copy(any, lyrics).map_err(|error| match error {
                    SongLibraryError::SectionNotInArrangement { section, .. } => {
                        SongLibraryError::UnknownSection(section)
                    }
                    error => error,
                })
            }
        }
    }
}

/// What a Song item holds.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SongContent {
    /// The liturgical moment, when it comes from a Song slot. It is not blank.
    pub moment: Option<String>,
    /// The identification Cue.
    pub identification: Identification,
    /// The Song, or none chosen yet.
    pub song: Option<ChosenSong>,
}

impl SongContent {
    /// The content without blank optional texts, or why its moment or its
    /// lyrics are refused.
    pub(super) fn checked(mut self) -> Result<Self, MassPlanError> {
        if self
            .moment
            .as_ref()
            .is_some_and(|moment| moment.trim().is_empty())
        {
            return Err(MassPlanError::BlankField(PlanField::Moment));
        }
        self.identification.title = unless_blank(self.identification.title);
        self.identification.credits = unless_blank(self.identification.credits);
        if let Some(song) = &self.song {
            song.check().map_err(MassPlanError::SongLyrics)?;
        }
        Ok(self)
    }

    /// The sections and Sequence the item holds itself.
    pub(in crate::mass_planning) fn lyrics(&self) -> Option<&ArrangementLyrics> {
        self.song.as_ref()?.lyrics()
    }

    /// What is missing from the lyrics the item holds itself. A section without
    /// words counts only when the Sequence places it (Decision 319).
    pub(super) fn gaps(&self) -> Vec<Gap> {
        let untitled =
            matches!(self.song, Some(ChosenSong::Own(_))) && self.identification.title.is_none();
        let mut gaps: Vec<Gap> = untitled.then_some(Gap::NoTitle).into_iter().collect();
        if let Some(lyrics) = self.lyrics() {
            if lyrics.sequence.is_empty() {
                gaps.push(Gap::EmptySequence);
            }
            let unknown = BTreeSet::new();
            let found = readiness(lyrics, &unknown, &unknown).findings.into_iter();
            gaps.extend(found.filter_map(|finding| match finding.kind {
                FindingKind::NoLyrics => finding.section.map(Gap::NoLyrics),
                _ => None,
            }));
        }
        gaps
    }
}
