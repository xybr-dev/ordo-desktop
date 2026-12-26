//! Archive, unarchive and permanent delete (Decision 37).
//!
//! Archiving sets the row's `archived_at` and writes no revision. Nothing here
//! reads content, so a damaged record is handled like any other. Deleting
//! removes a record's own rows in one transaction and nothing it names.

use domain::identity::{CelebrationId, MassPlanId};
use domain::mass_planning::{MassPlanError, PlanRecord};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use super::PlanningRemoval;
use super::rows;
use crate::parish_store::write::{WriteSteps, timestamp_text, write};
use crate::worker::Core;
use crate::{RecordKind, StorageError, map_error};

/// The statements of one kind of record. `?1` is its identity.
struct Statements {
    kind: RecordKind,
    id: String,
    /// Whether it is archived on its own.
    is_archived: &'static str,
    /// `?2` is the archive time, or null.
    set_archived: &'static str,
    revisions: &'static str,
}

impl Statements {
    fn of(record: PlanRecord) -> Self {
        match record {
            PlanRecord::Celebration(id) => Self {
                kind: RecordKind::Celebration,
                id: id.to_string(),
                is_archived: "SELECT archived_at IS NOT NULL FROM celebration WHERE id = ?1",
                set_archived: "UPDATE celebration SET archived_at = ?2 WHERE id = ?1",
                revisions: "SELECT COUNT(*) FROM celebration_revision WHERE celebration_id = ?1",
            },
            PlanRecord::Plan(id) => Self {
                kind: RecordKind::MassPlan,
                id: id.to_string(),
                is_archived: "SELECT archived_at IS NOT NULL FROM mass_plan WHERE id = ?1",
                set_archived: "UPDATE mass_plan SET archived_at = ?2 WHERE id = ?1",
                revisions: "SELECT COUNT(*) FROM mass_plan_revision WHERE plan_id = ?1",
            },
        }
    }
}

fn not_found(record: PlanRecord) -> StorageError {
    let (kind, id) = match record {
        PlanRecord::Celebration(id) => (RecordKind::Celebration, id.entity()),
        PlanRecord::Plan(id) => (RecordKind::MassPlan, id.entity()),
    };
    StorageError::NotFound { kind, id }
}

/// Whether the record is archived on its own, or `NotFound`.
fn is_archived(tx: &Transaction<'_>, record: PlanRecord) -> Result<bool, StorageError> {
    let statements = Statements::of(record);
    tx.query_row(statements.is_archived, params![statements.id], |row| {
        row.get(0)
    })
    .optional()
    .map_err(map_error)?
    .ok_or_else(|| not_found(record))
}

/// Refuses a change to an archived Celebration.
pub(super) fn require_active_celebration(
    tx: &Transaction<'_>,
    id: CelebrationId,
) -> Result<(), StorageError> {
    if is_archived(tx, PlanRecord::Celebration(id))? {
        return Err(StorageError::Archived {
            kind: RecordKind::Celebration,
        });
    }
    Ok(())
}

/// Refuses a change to a plan that is archived, or whose Celebration is.
pub(super) fn require_active_plan(
    tx: &Transaction<'_>,
    id: MassPlanId,
    celebration: CelebrationId,
) -> Result<(), StorageError> {
    require_active_celebration(tx, celebration)?;
    if is_archived(tx, PlanRecord::Plan(id))? {
        return Err(StorageError::Archived {
            kind: RecordKind::MassPlan,
        });
    }
    Ok(())
}

/// Deletes a Celebration's rows, refused while it has a plan. The caller has
/// checked that it may go.
pub(super) fn remove_celebration(
    tx: &Transaction<'_>,
    steps: &mut WriteSteps,
    id: CelebrationId,
) -> Result<(), StorageError> {
    let key = id.to_string();
    let plans = "SELECT 1 FROM mass_plan WHERE celebration_id = ?1";
    if rows::exists(tx, plans, &key)? {
        let error = MassPlanError::CelebrationHasPlans(id);
        return Err(StorageError::MassPlanRefused(error));
    }
    for sql in [
        "DELETE FROM celebration_revision WHERE celebration_id = ?1",
        "DELETE FROM celebration WHERE id = ?1",
    ] {
        write(tx, steps, sql, params![key])?;
    }
    Ok(())
}

/// Deletes a plan's rows. The caller has checked that it may go.
pub(super) fn remove_plan(
    tx: &Transaction<'_>,
    steps: &mut WriteSteps,
    id: MassPlanId,
) -> Result<(), StorageError> {
    for sql in [
        "DELETE FROM mass_plan_revision_image WHERE revision_id IN \
         (SELECT id FROM mass_plan_revision WHERE plan_id = ?1)",
        "DELETE FROM mass_plan_revision_origin WHERE revision_id IN \
         (SELECT id FROM mass_plan_revision WHERE plan_id = ?1)",
        "DELETE FROM mass_plan_revision WHERE plan_id = ?1",
        "DELETE FROM mass_plan_identity WHERE plan_id = ?1",
        "DELETE FROM mass_plan WHERE id = ?1",
    ] {
        write(tx, steps, sql, params![id.to_string()])?;
    }
    Ok(())
}

impl Core {
    pub(super) fn set_planning_archived(
        &mut self,
        record: PlanRecord,
        archive: bool,
    ) -> Result<(), StorageError> {
        let at = timestamp_text(self.timestamp())?;
        let (conn, _ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let statements = Statements::of(record);
        let kind = statements.kind;
        match (is_archived(&tx, record)?, archive) {
            (true, true) => return Err(StorageError::AlreadyArchived { kind }),
            (false, false) => return Err(StorageError::NotArchived { kind }),
            _ => {}
        }
        let values = params![statements.id, archive.then_some(at)];
        write(&tx, &mut steps, statements.set_archived, values)?;
        tx.commit().map_err(map_error)
    }

    pub(super) fn delete_celebration(&mut self, id: CelebrationId) -> Result<(), StorageError> {
        let (conn, _ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        if !is_archived(&tx, PlanRecord::Celebration(id))? {
            let kind = RecordKind::Celebration;
            return Err(StorageError::NotArchived { kind });
        }
        remove_celebration(&tx, &mut steps, id)?;
        tx.commit().map_err(map_error)
    }

    pub(super) fn delete_mass_plan(&mut self, id: MassPlanId) -> Result<(), StorageError> {
        let (conn, _ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let key = id.to_string();
        // The Celebration row may be missing from a damaged plan.
        let archived: bool = tx
            .query_row(
                "SELECT p.archived_at IS NOT NULL OR c.archived_at IS NOT NULL \
                 FROM mass_plan p LEFT JOIN celebration c ON c.id = p.celebration_id \
                 WHERE p.id = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_error)?
            .ok_or_else(|| not_found(PlanRecord::Plan(id)))?;
        if !archived {
            let kind = RecordKind::MassPlan;
            return Err(StorageError::NotArchived { kind });
        }
        remove_plan(&tx, &mut steps, id)?;
        tx.commit().map_err(map_error)
    }

    pub(super) fn planning_removal(
        &mut self,
        record: PlanRecord,
    ) -> Result<PlanningRemoval, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        is_archived(&tx, record)?;
        let statements = Statements::of(record);
        let revisions: i64 = tx
            .query_row(statements.revisions, params![statements.id], |row| {
                row.get(0)
            })
            .map_err(map_error)?;
        let revisions = usize::try_from(revisions)
            .map_err(|_| StorageError::Sqlite("impossible revision count".to_owned()))?;
        Ok(PlanningRemoval { revisions })
    }
}
