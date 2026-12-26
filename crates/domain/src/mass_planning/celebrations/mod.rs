//! The Celebration: one liturgical occasion, in no particular language
//! (Decisions 74, 87 and 90).

use std::collections::BTreeSet;

use crate::civil::CivilDate;
use crate::identity::{CelebrationId, RevisionId};
use crate::mass_planning::plans::MassPlanError;
use crate::mass_planning::templates::{CelebrationContext, LiturgicalDay, Season};
use crate::song_library::{ArchiveState, match_key};

/// The liturgical color of a Celebration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiturgicalColor {
    /// White.
    White,
    /// Red.
    Red,
    /// Green.
    Green,
    /// Violet.
    Violet,
    /// Rose.
    Rose,
    /// Black.
    Black,
    /// Gold.
    Gold,
}

/// The editable description of a Celebration.
///
/// The title is not blank. Tags are not blank and are unique ignoring case and
/// spacing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CelebrationDetails {
    /// The liturgical date.
    pub date: CivilDate,
    /// The title, as authored.
    pub title: String,
    /// The season, when known.
    pub season: Option<Season>,
    /// The liturgical color.
    pub color: Option<LiturgicalColor>,
    /// The kind of day, when the operator gives one.
    pub day: Option<LiturgicalDay>,
    /// Parish applicability tags, in the order given.
    pub tags: Vec<String>,
}

impl CelebrationDetails {
    /// A date and a title with nothing else.
    pub fn new(date: CivilDate, title: impl Into<String>) -> Self {
        Self {
            date,
            title: title.into(),
            season: None,
            color: None,
            day: None,
            tags: Vec::new(),
        }
    }

    /// Adds a tag after the others, without the spaces around it.
    pub fn add_tag(&mut self, tag: &str) -> Result<(), MassPlanError> {
        Self::check_tag(&self.tags, tag)?;
        self.tags.push(tag.trim().to_owned());
        Ok(())
    }

    /// Whether `tag` may join `tags`.
    pub fn check_tag(tags: &[String], tag: &str) -> Result<(), MassPlanError> {
        let key = match_key(tag);
        if key.is_empty() {
            return Err(MassPlanError::BlankTag);
        }
        if tags.iter().any(|held| match_key(held) == key) {
            return Err(MassPlanError::DuplicateTag);
        }
        Ok(())
    }

    pub(in crate::mass_planning) fn check(&self) -> Result<(), MassPlanError> {
        if self.title.trim().is_empty() {
            return Err(MassPlanError::BlankTitle);
        }
        let mut seen = BTreeSet::new();
        for tag in &self.tags {
            let key = match_key(tag);
            if key.is_empty() {
                return Err(MassPlanError::BlankTag);
            }
            if !seen.insert(key) {
                return Err(MassPlanError::DuplicateTag);
            }
        }
        Ok(())
    }
}

/// One Celebration. Changes go through
/// [`MassPlans`](crate::mass_planning::MassPlans).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Celebration {
    pub(in crate::mass_planning) id: CelebrationId,
    pub(in crate::mass_planning) revision: RevisionId,
    pub(in crate::mass_planning) details: CelebrationDetails,
    /// Not part of a revision.
    pub(in crate::mass_planning) archive: ArchiveState,
}

impl Celebration {
    /// Stable identity.
    pub fn id(&self) -> CelebrationId {
        self.id
    }

    /// Identifies the saved state.
    pub fn revision(&self) -> RevisionId {
        self.revision
    }

    /// The date, title and calendar metadata.
    pub fn details(&self) -> &CelebrationDetails {
        &self.details
    }

    /// Whether it is archived, with all its plans.
    pub fn archive_state(&self) -> ArchiveState {
        self.archive
    }

    /// Whether it is in History on `today`, the local date, with its Masses.
    pub fn is_past(&self, today: CivilDate) -> bool {
        self.details.date < today
    }

    /// What conditional rules may know. A Sunday date gives the kind of day
    /// when none is given.
    pub fn context(&self) -> CelebrationContext {
        let sunday = self.details.date.is_sunday();
        CelebrationContext {
            day: self
                .details
                .day
                .or_else(|| sunday.then_some(LiturgicalDay::Sunday)),
            season: self.details.season,
        }
    }
}

/// One stored Celebration to rebuild.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HydrateCelebration {
    /// The stored identity.
    pub id: CelebrationId,
    /// The revision that saved it.
    pub revision: RevisionId,
    /// The stored description.
    pub details: CelebrationDetails,
    /// Whether it is archived.
    pub archive_state: ArchiveState,
}

impl From<&Celebration> for HydrateCelebration {
    fn from(celebration: &Celebration) -> Self {
        Self {
            id: celebration.id,
            revision: celebration.revision,
            details: celebration.details.clone(),
            archive_state: celebration.archive,
        }
    }
}
