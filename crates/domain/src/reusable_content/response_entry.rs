//! A Response or prayer entry of the Library.

use crate::identity::{ExchangeId, ResponseEntryId, RevisionId, Timestamp};
use crate::reusable_content::error::ReusableContentError;
use crate::reusable_content::response::ResponseContent;
use crate::reusable_content::saved::{ReferenceKind, Saved, check_copy_ids};
use crate::song_library::ArchiveState;

/// What an incomplete Response or prayer is missing. It never blocks saving.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResponseFinding {
    /// The entry has no exchange.
    NoExchange,
    /// This exchange's response is blank.
    BlankResponse(ExchangeId),
}

/// One saved state of a Response or prayer. The name is trimmed and not blank,
/// and the content is valid.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResponseEntry {
    id: ResponseEntryId,
    saved: Saved,
    content: ResponseContent,
}

impl ResponseEntry {
    /// A new active entry.
    pub fn new(
        id: ResponseEntryId,
        name: &str,
        content: ResponseContent,
        revision: RevisionId,
    ) -> Result<Self, ReusableContentError> {
        Self::hydrate(id, name, content, revision, ArchiveState::Active)
    }

    /// Rebuilds a stored entry, under the same rules as a new one.
    pub fn hydrate(
        id: ResponseEntryId,
        name: &str,
        content: ResponseContent,
        revision: RevisionId,
        archive: ArchiveState,
    ) -> Result<Self, ReusableContentError> {
        Ok(Self {
            id,
            saved: Saved::new(name, revision, archive)?,
            content: content.checked()?,
        })
    }

    pub fn id(&self) -> ResponseEntryId {
        self.id
    }

    pub fn name(&self) -> &str {
        self.saved.name()
    }

    pub fn content(&self) -> &ResponseContent {
        &self.content
    }

    /// Identifies this saved state of the name and content.
    pub fn revision(&self) -> RevisionId {
        self.saved.revision()
    }

    pub fn archive_state(&self) -> ArchiveState {
        self.saved.archive_state()
    }

    /// Replaces the content, as a new revision.
    pub fn edit(
        &mut self,
        content: ResponseContent,
        revision: RevisionId,
    ) -> Result<(), ReusableContentError> {
        self.saved.check_change(revision)?;
        self.content = content.checked()?;
        self.saved.set_revision(revision);
        Ok(())
    }

    /// Renames the entry, as a new revision.
    pub fn rename(&mut self, name: &str, revision: RevisionId) -> Result<(), ReusableContentError> {
        self.saved.rename(name, revision)
    }

    /// Retires the entry without changing its revision.
    pub fn archive(&mut self, at: Timestamp) -> Result<(), ReusableContentError> {
        self.saved.archive(at)
    }

    /// Returns an archived entry to use without changing its revision.
    pub fn restore(&mut self) -> Result<(), ReusableContentError> {
        self.saved.restore()
    }

    /// Whether the entry may be permanently deleted: it is archived and nothing
    /// refers to it. `references` are the kinds of record that name it in any
    /// retained revision.
    pub fn check_delete(&self, references: &[ReferenceKind]) -> Result<(), ReusableContentError> {
        self.saved.check_delete(references)
    }

    /// An independent active copy. `exchanges` gives each exchange, in order,
    /// its new identity.
    pub fn duplicate(
        &self,
        id: ResponseEntryId,
        revision: RevisionId,
        name: &str,
        exchanges: &[ExchangeId],
    ) -> Result<Self, ReusableContentError> {
        if id == self.id {
            return Err(ReusableContentError::DuplicateIdentity);
        }
        let saved = self.saved.copy(name, revision)?;
        check_copy_ids(
            self.content.exchanges.iter().map(|exchange| exchange.id),
            exchanges,
            ReusableContentError::DuplicateExchange,
        )?;
        let mut content = self.content.clone();
        for (exchange, new) in content.exchanges.iter_mut().zip(exchanges) {
            exchange.id = *new;
        }
        Ok(Self { id, saved, content })
    }

    /// What is missing, in exchange order.
    pub fn findings(&self) -> Vec<ResponseFinding> {
        if self.content.exchanges.is_empty() {
            return vec![ResponseFinding::NoExchange];
        }
        self.content
            .exchanges
            .iter()
            .filter(|exchange| exchange.response.text.trim().is_empty())
            .map(|exchange| ResponseFinding::BlankResponse(exchange.id))
            .collect()
    }
}
