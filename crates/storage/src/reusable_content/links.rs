//! Links from Mass plans and Mass templates to entries.
//!
//! Canonical content spells a link as `"response_prayer":{"entry":"…"}` or
//! `"general_presentation":{"entry":"…"}`, which also finds it in a revision
//! that no longer decodes, and keeps the two kinds apart. No text an operator
//! types can spell it, since its quotes would be escaped.

use domain::identity::{EntityId, GeneralPresentationId, ResponseEntryId, RevisionId};
use domain::mass_planning::{LinkedEntry, TemplateItemKind};
use domain::reusable_content::ReferenceKind;
use rusqlite::{OptionalExtension, Transaction, params};

use super::EntryUses;
use crate::mass_planning::rows;
use crate::{RecordKind, StorageError, map_error};

impl From<LinkedEntry> for EntryLink {
    fn from(entry: LinkedEntry) -> Self {
        match entry {
            LinkedEntry::Response(id) => Self::Response(id),
            LinkedEntry::Presentation(id) => Self::Presentation(id),
        }
    }
}

/// One entry that content can link.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum EntryLink {
    Response(ResponseEntryId),
    Presentation(GeneralPresentationId),
}

impl EntryLink {
    /// The link an item of this kind holds, if it holds one.
    pub(crate) fn of(kind: &TemplateItemKind) -> Option<Self> {
        match kind {
            TemplateItemKind::ResponsePrayer { entry } => Some(Self::Response(*entry)),
            TemplateItemKind::GeneralPresentation { entry } => Some(Self::Presentation(*entry)),
            _ => None,
        }
    }

    fn parts(self) -> (RecordKind, EntityId, &'static str, &'static str) {
        match self {
            Self::Response(id) => (
                RecordKind::ResponseEntry,
                id.entity(),
                "SELECT 1 FROM response_entry WHERE id = ?1",
                "\"response_prayer\":{\"entry\":\"",
            ),
            Self::Presentation(id) => (
                RecordKind::GeneralPresentation,
                id.entity(),
                "SELECT 1 FROM general_presentation WHERE id = ?1",
                "\"general_presentation\":{\"entry\":\"",
            ),
        }
    }

    /// The text that names this entry in stored content.
    fn spelled(self) -> String {
        let (_, id, _, before) = self.parts();
        [before, &id.to_string(), "\""].concat()
    }

    /// Refuses a revision that is not one of this entry's. Its content is not
    /// read, so a damaged revision stays linked.
    pub(crate) fn require_revision(
        self,
        tx: &Transaction<'_>,
        revision: RevisionId,
    ) -> Result<(), StorageError> {
        let (_, id, _, _) = self.parts();
        let sql = match self {
            Self::Response(_) => {
                "SELECT 1 FROM response_entry_revision WHERE id = ?1 AND entry_id = ?2"
            }
            Self::Presentation(_) => {
                "SELECT 1 FROM general_presentation_revision \
                 WHERE id = ?1 AND presentation_id = ?2"
            }
        };
        let found = tx
            .query_row(sql, params![revision.to_string(), id.to_string()], |_| {
                Ok(())
            })
            .optional()
            .map_err(map_error)?;
        found.ok_or(StorageError::MissingReference {
            kind: RecordKind::Revision,
            id: revision.entity(),
        })
    }

    /// Refuses a link to an entry that is not stored.
    pub(crate) fn require_stored(self, tx: &Transaction<'_>) -> Result<(), StorageError> {
        let (kind, id, sql, _) = self.parts();
        if rows::exists(tx, sql, &id.to_string())? {
            Ok(())
        } else {
            Err(StorageError::MissingReference { kind, id })
        }
    }
}

fn count(tx: &Transaction<'_>, sql: &'static str, spelled: &str) -> Result<usize, StorageError> {
    let value: i64 = tx
        .query_row(sql, params![spelled], |row| row.get(0))
        .map_err(map_error)?;
    Ok(usize::try_from(value).unwrap_or(0))
}

/// The kinds of record that link the entry in any revision, in the domain's
/// order. Presentation snapshots have no table yet; T4.1 adds them here.
pub(super) fn references(
    tx: &Transaction<'_>,
    link: EntryLink,
) -> Result<Vec<ReferenceKind>, StorageError> {
    let spelled = link.spelled();
    let mut kinds = Vec::new();
    for (kind, sql) in [
        (
            ReferenceKind::MassPlan,
            "SELECT COUNT(*) FROM mass_plan_revision WHERE instr(content, ?1) > 0",
        ),
        (
            ReferenceKind::MassTemplate,
            "SELECT COUNT(*) FROM mass_template_revision WHERE instr(content, ?1) > 0",
        ),
    ] {
        if count(tx, sql, &spelled)? > 0 {
            kinds.push(kind);
        }
    }
    Ok(kinds)
}

/// How many plans and templates link the entry now, archived templates
/// included.
pub(super) fn uses(tx: &Transaction<'_>, link: EntryLink) -> Result<EntryUses, StorageError> {
    let spelled = link.spelled();
    Ok(EntryUses {
        mass_plans: count(
            tx,
            "SELECT COUNT(DISTINCT plan_id) FROM mass_plan_revision r WHERE NOT EXISTS \
             (SELECT 1 FROM mass_plan_revision child WHERE child.parent_id = r.id) \
             AND instr(r.content, ?1) > 0",
            &spelled,
        )?,
        mass_templates: count(
            tx,
            "SELECT COUNT(DISTINCT template_id) FROM mass_template_revision r WHERE NOT EXISTS \
             (SELECT 1 FROM mass_template_revision child WHERE child.parent_id = r.id) \
             AND instr(r.content, ?1) > 0",
            &spelled,
        )?,
    })
}
