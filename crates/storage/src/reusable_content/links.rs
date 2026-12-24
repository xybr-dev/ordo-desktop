//! Links from Mass plans and Mass templates to entries.
//!
//! Canonical content spells a link as `"response_prayer":{"entry":"…"}` or
//! `"general_presentation":{"entry":"…"}`, which also finds it in a revision
//! that no longer decodes, and keeps the two kinds apart. No text an operator
//! types can spell it, since its quotes would be escaped.

use domain::identity::{EntityId, GeneralPresentationId, ResponseEntryId};
use domain::mass_planning::TemplateItemKind;
use domain::reusable_content::ReferenceKind;
use rusqlite::{Transaction, params};

use super::EntryUses;
use crate::mass_planning::rows;
use crate::{RecordKind, StorageError, map_error};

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
/// order. Presentation snapshots have no table yet; T3.14 adds them here.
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
