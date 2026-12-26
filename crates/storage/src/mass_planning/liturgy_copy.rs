//! Copying a reviewed liturgy file into several Mass plans at once, and where a
//! revision's words came from (Decision 289).

use std::collections::BTreeMap;

use domain::civil::CivilDate;
use domain::identity::{EntityId, HistorySessionId, MassPlanId, RevisionId, Timestamp};
use rusqlite::{Transaction, TransactionBehavior, params};

use super::plan_write::{PlanEdit, save_over};
use super::{MassPlanContent, MassPlanRecord, celebrations};
use crate::parish_store::write::{WriteSteps, require_distinct, write};
use crate::worker::{Core, Sources};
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
    /// The date that its Celebration had in that review.
    pub date: CivilDate,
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
            | StorageError::CelebrationMoved { .. }
            | StorageError::RevisionIntegrity { .. }
            | StorageError::MassPlanRefused(_)
            | StorageError::MissingReference { .. }
    )
}

/// Saves one plan as it was reviewed. A Celebration that moved leaves the
/// plan's own revision as it was, so its date is compared too.
fn save_reviewed(
    tx: &Transaction<'_>,
    ids: &mut Sources,
    steps: &mut WriteSteps,
    copy: LiturgyCopy,
    session: HistorySessionId,
    at: Timestamp,
) -> Result<MassPlanRecord, StorageError> {
    let edit = PlanEdit {
        id: copy.plan,
        content: copy.content,
        session,
        expected: copy.reviewed,
    };
    let stored = save_over(tx, ids, steps, edit, at)?;
    let celebration = stored.plan.celebration();
    let now = celebrations::record(tx, celebration)?.celebration;
    if now.details().date != copy.date {
        return Err(StorageError::CelebrationMoved { id: celebration });
    }
    Ok(stored)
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
        copies: Vec<LiturgyCopy>,
    ) -> Result<Vec<MassPlanRecord>, StorageError> {
        if copies.is_empty() {
            return Ok(Vec::new());
        }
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
        // Its own session, so that History never groups it with other edits.
        let session = HistorySessionId::from_entity(EntityId::from_random_bytes(ids.next_bytes()));
        let mut refused = Vec::new();
        let mut saved = Vec::with_capacity(copies.len());
        for copy in copies {
            let (plan, reviewed) = (copy.plan, copy.reviewed);
            let stored = match save_reviewed(&tx, ids, &mut steps, copy, session, at) {
                Ok(stored) => stored,
                Err(error) if is_about_the_plan(&error) => {
                    refused.push((plan, error));
                    continue;
                }
                Err(error) => return Err(error),
            };
            let revision = stored.plan.revision();
            if revision != reviewed {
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
        // Dropping the transaction takes back what was written.
        if !refused.is_empty() {
            return Err(StorageError::LiturgyCopyRefused(refused));
        }
        tx.commit().map_err(map_error)?;
        Ok(saved)
    }
}
