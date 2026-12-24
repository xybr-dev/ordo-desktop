//! Mass templates: their records and linear revision chains (Decisions 77, 78,
//! 140, 141, 286 and 287).
//!
//! A template's current state is its revision without a child. Its language,
//! fallback role and archive state are on its row and write no revision. Every
//! write is one immediate transaction.

pub(crate) mod content;
mod read;
mod write;

use domain::identity::{HistorySessionId, MassTemplateId, RevisionId, Timestamp};
use domain::mass_planning::{MassTemplate, TemplateDetails, TemplateItem};
use domain::mass_sections::MassSections;
use domain::revisions::RevisionKind;

use crate::StorageError;

/// What one revision saves.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassTemplateContent {
    pub name: String,
    pub details: TemplateDetails,
    pub sections: MassSections<TemplateItem>,
}

impl From<&MassTemplate> for MassTemplateContent {
    fn from(template: &MassTemplate) -> Self {
        Self {
            name: template.name().to_owned(),
            details: template.details().clone(),
            sections: template.sections().clone(),
        }
    }
}

/// One stored template in its current state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassTemplateRecord {
    pub template: MassTemplate,
    pub created_at: Timestamp,
    /// When the template was archived, if it has been.
    pub archived_at: Option<Timestamp>,
    /// When the current content was saved.
    pub edited_at: Timestamp,
}

/// A template whose current state cannot be read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DamagedMassTemplate {
    pub id: MassTemplateId,
    pub error: StorageError,
    pub is_fallback: bool,
    pub is_archived: bool,
    /// `None` when there is no single current revision with a readable time.
    pub edited_at: Option<Timestamp>,
}

/// Every stored template, ordered by creation time and identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassTemplateList {
    pub templates: Vec<MassTemplateRecord>,
    /// Templates left out of `templates` because they are damaged.
    pub damaged: Vec<DamagedMassTemplate>,
}

/// One saved state in a template's history.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassTemplateRevision {
    pub content: MassTemplateContent,
    /// The revision before it; `None` for the creation revision.
    pub parent: Option<RevisionId>,
    pub kind: RevisionKind,
    /// The History session an `Edit` revision belongs to.
    pub session: Option<HistorySessionId>,
    /// The revision a `Restoration` brought back.
    pub restored_from: Option<RevisionId>,
    pub created_at: Timestamp,
}

/// One place in a template's history, readable or damaged.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassTemplateHistoryEntry {
    pub id: RevisionId,
    /// `None` when the stored time cannot be read.
    pub created_at: Option<Timestamp>,
    /// The saved state, or why it cannot be read or restored.
    pub revision: Result<MassTemplateRevision, StorageError>,
}

#[cfg(test)]
mod tests {
    #[test]
    fn sql_is_never_built_from_strings() {
        let sources = [
            ("content.rs", include_str!("content.rs")),
            ("read.rs", include_str!("read.rs")),
            ("write.rs", include_str!("write.rs")),
        ];
        for (name, text) in sources {
            for needle in ["format!", "execute_batch", "concat!", "push_str"] {
                assert!(!text.contains(needle), "{name} contains {needle}");
            }
        }
    }
}
