//! Copying a reviewed liturgy file into several Mass plans at once, and where a
//! revision's words came from (Decision 289).

use std::collections::BTreeMap;

use domain::identity::{EntityId, HistorySessionId, MassPlanId, RevisionId};
use rusqlite::{Transaction, TransactionBehavior, params};

use super::plan_read::{TABLE, plan_row};
use super::plan_write::{PlanEdit, save_over};
use super::{MassPlanContent, MassPlanRecord, archive, rows};
use crate::parish_store::write::{WriteSteps, require_distinct, write};
use crate::worker::Core;
use crate::{StorageError, map_error};

/// No file name on Windows is longer.
const MAX_FILE_NAME_CHARS: usize = 255;

/// The liturgy file whose words a plan revision took. Information only: no rule
/// reads it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiturgyOrigin {
    /// The file's name as given, never a path.
    pub file_name: String,
    /// The identity of the document in the file.
    pub document: EntityId,
    /// Where the document says its texts came from.
    pub source: Option<String>,
}

/// An origin that is stored but cannot be read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DamagedOrigin;

/// The new content of one plan of a reviewed liturgy file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiturgyCopy {
    pub plan: MassPlanId,
    /// The revision that the operator reviewed.
    pub reviewed: RevisionId,
    pub content: MassPlanContent,
}

/// Why `name` is not kept as a file name.
fn name_problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("blank")
    } else if name.contains(['/', '\\', ':']) {
        Some("a path")
    } else if name.chars().count() > MAX_FILE_NAME_CHARS {
        Some("too long")
    } else {
        None
    }
}

/// Whether the error is about one plan, so that the review can be made again
/// without it or from its present state.
fn is_about_the_plan(error: &StorageError) -> bool {
    matches!(
        error,
        StorageError::NotFound { .. }
            | StorageError::Archived { .. }
            | StorageError::StaleRevision { .. }
            | StorageError::RevisionIntegrity { .. }
            | StorageError::MassPlanRefused(_)
            | StorageError::MissingReference { .. }
    )
}

/// Refuses a plan that is not as it was reviewed.
fn require_as_reviewed(tx: &Transaction<'_>, copy: &LiturgyCopy) -> Result<(), StorageError> {
    let celebration = plan_row(tx, copy.plan)?.celebration;
    archive::require_active_plan(tx, copy.plan, celebration)?;
    rows::require_current(tx, &TABLE, copy.plan.entity(), copy.reviewed)
}

/// What the revisions of one plan say of their origin. A revision without one
/// is not listed.
pub(super) fn origins(
    tx: &Transaction<'_>,
    plan: MassPlanId,
) -> Result<BTreeMap<RevisionId, Result<LiturgyOrigin, DamagedOrigin>>, StorageError> {
    let mut found = BTreeMap::new();
    let mut statement = tx
        .prepare(
            "SELECT o.revision_id, o.file_name, o.document_id, o.source \
             FROM mass_plan_revision_origin o \
             JOIN mass_plan_revision r ON r.id = o.revision_id WHERE r.plan_id = ?1",
        )
        .map_err(map_error)?;
    let mut rows = statement
        .query(params![plan.to_string()])
        .map_err(map_error)?;
    while let Some(row) = rows.next().map_err(map_error)? {
        // The History reports a revision whose own identity cannot be read.
        let Some(revision) = text(row, 0).and_then(|id| id.parse().ok()) else {
            continue;
        };
        found.insert(revision, origin(row).ok_or(DamagedOrigin));
    }
    Ok(found)
}

fn text(row: &rusqlite::Row<'_>, column: usize) -> Option<String> {
    row.get(column).ok()
}

fn origin(row: &rusqlite::Row<'_>) -> Option<LiturgyOrigin> {
    Some(LiturgyOrigin {
        file_name: text(row, 1).filter(|name| name_problem(name).is_none())?,
        document: EntityId::parse(&text(row, 2)?).ok()?,
        source: row.get(3).ok()?,
    })
}

impl Core {
    pub(super) fn copy_liturgy(
        &mut self,
        origin: LiturgyOrigin,
        session: HistorySessionId,
        copies: Vec<LiturgyCopy>,
    ) -> Result<Vec<MassPlanRecord>, StorageError> {
        if let Some(reason) = name_problem(&origin.file_name) {
            return Err(StorageError::InvalidInput {
                field: "file name",
                reason,
            });
        }
        let plans: Vec<_> = copies.iter().map(|copy| copy.plan).collect();
        require_distinct("Mass plans", &plans)?;
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let mut refused = Vec::new();
        for copy in &copies {
            match require_as_reviewed(&tx, copy) {
                Ok(()) => {}
                Err(error) if is_about_the_plan(&error) => refused.push((copy.plan, error)),
                Err(error) => return Err(error),
            }
        }
        if !refused.is_empty() {
            return Err(StorageError::LiturgyCopyRefused(refused));
        }
        let mut saved = Vec::with_capacity(copies.len());
        for copy in copies {
            let edit = PlanEdit {
                id: copy.plan,
                content: copy.content,
                session,
                expected: copy.reviewed,
            };
            let stored = save_over(&tx, ids, &mut steps, edit, at).map_err(|error| {
                if is_about_the_plan(&error) {
                    StorageError::LiturgyCopyRefused(vec![(copy.plan, error)])
                } else {
                    error
                }
            })?;
            let revision = stored.plan.revision();
            if revision != copy.reviewed {
                write(
                    &tx,
                    &mut steps,
                    "INSERT INTO mass_plan_revision_origin \
                     (revision_id, file_name, document_id, source) VALUES (?1, ?2, ?3, ?4)",
                    params![
                        revision.to_string(),
                        origin.file_name,
                        origin.document.to_string(),
                        origin.source
                    ],
                )?;
            }
            saved.push(stored);
        }
        tx.commit().map_err(map_error)?;
        Ok(saved)
    }
}
