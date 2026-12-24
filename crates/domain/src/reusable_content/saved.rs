//! The rules both kinds of entry follow outside their content.

use std::collections::BTreeSet;

use crate::identity::{RevisionId, Timestamp};
use crate::reusable_content::error::ReusableContentError;
use crate::song_library::ArchiveState;

/// A kind of record that can refer to an entry, in the order a refusal names
/// them.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ReferenceKind {
    /// A Mass plan.
    MassPlan,
    /// A Mass template.
    MassTemplate,
    /// An immutable Presentation snapshot.
    PresentationSnapshot,
}

impl ReferenceKind {
    /// The records of this kind, as a refusal names them.
    pub(super) fn plural(self) -> &'static str {
        match self {
            Self::MassPlan => "Mass plans",
            Self::MassTemplate => "Mass templates",
            Self::PresentationSnapshot => "Presentation snapshots",
        }
    }
}

/// The first identity that appears a second time.
pub(crate) fn first_repeat<T: Copy + Ord>(ids: impl IntoIterator<Item = T>) -> Option<T> {
    let mut seen = BTreeSet::new();
    ids.into_iter().find(|id| !seen.insert(*id))
}

/// Checks that a copy has one identity per part, none repeated and none of the
/// source's.
pub(super) fn check_copy_ids<T: Copy + Ord>(
    source: impl ExactSizeIterator<Item = T>,
    new: &[T],
    repeated: fn(T) -> ReusableContentError,
) -> Result<(), ReusableContentError> {
    if new.len() != source.len() {
        return Err(ReusableContentError::IdentityCount {
            expected: source.len(),
            given: new.len(),
        });
    }
    match first_repeat(source.chain(new.iter().copied())) {
        Some(id) => Err(repeated(id)),
        None => Ok(()),
    }
}

/// An entry's name, revision and archive state. The name is trimmed and not
/// blank.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Saved {
    name: String,
    revision: RevisionId,
    archive: ArchiveState,
}

impl Saved {
    pub(super) fn new(
        name: &str,
        revision: RevisionId,
        archive: ArchiveState,
    ) -> Result<Self, ReusableContentError> {
        Ok(Self {
            name: trimmed_name(name)?,
            revision,
            archive,
        })
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn revision(&self) -> RevisionId {
        self.revision
    }

    pub(super) fn archive_state(&self) -> ArchiveState {
        self.archive
    }

    /// Whether the entry may take a change saved as `revision`.
    pub(super) fn check_change(&self, revision: RevisionId) -> Result<(), ReusableContentError> {
        if self.archive.is_archived() {
            return Err(ReusableContentError::Archived);
        }
        if revision == self.revision {
            return Err(ReusableContentError::RevisionUnchanged);
        }
        Ok(())
    }

    /// Records a change that [`Saved::check_change`] allowed.
    pub(super) fn set_revision(&mut self, revision: RevisionId) {
        self.revision = revision;
    }

    pub(super) fn rename(
        &mut self,
        name: &str,
        revision: RevisionId,
    ) -> Result<(), ReusableContentError> {
        self.check_change(revision)?;
        self.name = trimmed_name(name)?;
        self.revision = revision;
        Ok(())
    }

    pub(super) fn archive(&mut self, at: Timestamp) -> Result<(), ReusableContentError> {
        if self.archive.is_archived() {
            return Err(ReusableContentError::AlreadyArchived);
        }
        self.archive.archive(at);
        Ok(())
    }

    pub(super) fn restore(&mut self) -> Result<(), ReusableContentError> {
        if !self.archive.is_archived() {
            return Err(ReusableContentError::NotArchived);
        }
        self.archive.restore();
        Ok(())
    }

    /// Refuses permanent deletion of an active entry, or while any record
    /// refers to it.
    pub(super) fn check_delete(
        &self,
        references: &[ReferenceKind],
    ) -> Result<(), ReusableContentError> {
        if !self.archive.is_archived() {
            return Err(ReusableContentError::NotArchived);
        }
        let kinds: BTreeSet<ReferenceKind> = references.iter().copied().collect();
        if kinds.is_empty() {
            return Ok(());
        }
        Err(ReusableContentError::Referenced(
            kinds.into_iter().collect(),
        ))
    }

    /// The active state of a copy, which may come from an archived entry.
    pub(super) fn copy(
        &self,
        name: &str,
        revision: RevisionId,
    ) -> Result<Self, ReusableContentError> {
        if revision == self.revision {
            return Err(ReusableContentError::DuplicateRevision);
        }
        Self::new(name, revision, ArchiveState::Active)
    }
}

fn trimmed_name(name: &str) -> Result<String, ReusableContentError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ReusableContentError::BlankName);
    }
    Ok(name.to_owned())
}
