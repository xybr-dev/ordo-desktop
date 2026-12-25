//! Responses & Prayers and General Presentations: their records and linear
//! revision chains (Decision 257).
//!
//! An entry's current state is its revision without a child. Name and content
//! are revision content; the archive state is on the entry's row and writes no
//! revision. Every write is one immediate transaction. The two kinds share the
//! code in `entries`, not tables or a content format.

mod api;
pub(crate) mod entries;
pub(crate) mod links;
pub(crate) mod presentation_content;
pub(crate) mod presentations;
pub(crate) mod response_content;
pub(crate) mod responses;

use domain::identity::{GeneralPresentationId, ResponseEntryId, Timestamp};
use domain::reusable_content::{
    GeneralPresentation, PresentationContent, ResponseContent, ResponseEntry,
};

use crate::{PlanningHistoryEntry, PlanningRevision, StorageError};

/// What one revision of an entry saves.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamedContent<C> {
    pub name: String,
    pub content: C,
}

/// One stored entry in its current state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReusableRecord<E> {
    pub entry: E,
    pub created_at: Timestamp,
    /// When the entry was archived, if it has been.
    pub archived_at: Option<Timestamp>,
    /// When the current content was saved.
    pub edited_at: Timestamp,
}

/// An entry whose current state cannot be read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DamagedReusableEntry<I> {
    pub id: I,
    pub error: StorageError,
    pub is_archived: bool,
    /// `None` when there is no single current revision with a readable time.
    pub edited_at: Option<Timestamp>,
}

/// Every stored entry of one kind, archived ones included, ordered by creation
/// time and identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReusableList<E, I> {
    pub entries: Vec<ReusableRecord<E>>,
    /// Entries left out of `entries` because they are damaged.
    pub damaged: Vec<DamagedReusableEntry<I>>,
}

/// How many records link an entry in their current revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntryUses {
    pub mass_plans: usize,
    pub mass_templates: usize,
}

/// What links an entry: how many records now, and whether any revision does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntryLinked {
    pub now: EntryUses,
    pub ever: bool,
}

pub type ResponseEntryContent = NamedContent<ResponseContent>;
pub type ResponseEntryRecord = ReusableRecord<ResponseEntry>;
pub type DamagedResponseEntry = DamagedReusableEntry<ResponseEntryId>;
pub type ResponseEntryList = ReusableList<ResponseEntry, ResponseEntryId>;
pub type ResponseEntryRevision = PlanningRevision<ResponseEntryContent>;
pub type ResponseEntryHistoryEntry = PlanningHistoryEntry<ResponseEntryContent>;

pub type GeneralPresentationContent = NamedContent<PresentationContent>;
pub type GeneralPresentationRecord = ReusableRecord<GeneralPresentation>;
pub type DamagedGeneralPresentation = DamagedReusableEntry<GeneralPresentationId>;
pub type GeneralPresentationList = ReusableList<GeneralPresentation, GeneralPresentationId>;
pub type GeneralPresentationRevision = PlanningRevision<GeneralPresentationContent>;
pub type GeneralPresentationHistoryEntry = PlanningHistoryEntry<GeneralPresentationContent>;

#[cfg(test)]
mod tests {
    #[test]
    fn sql_is_never_built_from_strings() {
        let sources = [
            ("entries.rs", include_str!("entries.rs")),
            ("links.rs", include_str!("links.rs")),
            ("presentations.rs", include_str!("presentations.rs")),
            ("responses.rs", include_str!("responses.rs")),
        ];
        for (name, text) in sources {
            for needle in ["format!", "execute_batch", "concat!", "push_str"] {
                assert!(!text.contains(needle), "{name} contains {needle}");
            }
        }
    }
}
