//! Reading and writing Celebrations.

use domain::identity::{CelebrationId, HistorySessionId, RevisionId, Timestamp};
use domain::mass_planning::CelebrationDetails;
use domain::song_library::ArchiveState;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use super::rows::{self, Link, Table};
use super::{
    CelebrationList, CelebrationRecord, DamagedCelebration, MassPlanningList, PlanningHistoryEntry,
    PlanningRevision, archive, celebration_content as content, plan_read,
};
use crate::chain::read_error;
use crate::parish_store::write::{WriteSteps, insert_entity, timestamp_text, write};
use crate::worker::{Core, Sources};
use crate::{RecordKind, StorageError, map_error};

pub(super) const TABLE: Table = Table {
    head: "SELECT id FROM celebration_revision WHERE celebration_id = ?1 AND NOT EXISTS \
           (SELECT 1 FROM celebration_revision child \
           WHERE child.parent_id = celebration_revision.id) ORDER BY id LIMIT 2",
    chain: "SELECT id, parent_id, created_at FROM celebration_revision \
            WHERE celebration_id = ?1 ORDER BY id",
    load: "SELECT celebration_id, parent_id, kind, session_id, restored_from_id, content, \
           content_sha256, created_at, NULL FROM celebration_revision WHERE id = ?1",
    insert: "INSERT INTO celebration_revision (id, celebration_id, parent_id, kind, session_id, \
             restored_from_id, content, content_sha256, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    values: 9,
};

fn not_found(id: CelebrationId) -> StorageError {
    StorageError::NotFound {
        kind: RecordKind::Celebration,
        id: id.entity(),
    }
}

/// When the Celebration was created and its archive state, or `NotFound`.
fn row(tx: &Transaction<'_>, id: CelebrationId) -> Result<(Timestamp, ArchiveState), StorageError> {
    // An unreadable row is reported against the latest revision.
    let damaged = || match rows::head(tx, &TABLE, id.entity()) {
        Ok(id) => StorageError::RevisionIntegrity { id },
        Err(error) => error,
    };
    let (created, archived) = tx
        .query_row(
            "SELECT created_at, archived_at FROM celebration WHERE id = ?1",
            params![id.to_string()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()
        .map_err(|error| read_error(error, damaged()))?
        .ok_or_else(|| not_found(id))?;
    let created = Timestamp::parse(&created).map_err(|_| damaged())?;
    let archived = rows::archive_state(archived.as_deref()).ok_or_else(damaged)?;
    Ok((created, archived))
}

/// Reads, verifies and decodes one revision.
fn load(
    tx: &Transaction<'_>,
    id: RevisionId,
) -> Result<(CelebrationId, PlanningRevision<CelebrationDetails>), StorageError> {
    let damaged = || StorageError::RevisionIntegrity { id };
    let row = rows::load(tx, &TABLE, id)?;
    let details = content::decode(&row.text).ok_or_else(damaged)?;
    let owner = CelebrationId::from_entity(row.owner);
    content::checked(owner, id, details.clone(), ArchiveState::Active).map_err(|_| damaged())?;
    Ok((owner, row.revision(details)))
}

/// One Celebration in its current state.
pub(super) fn record(
    tx: &Transaction<'_>,
    id: CelebrationId,
) -> Result<CelebrationRecord, StorageError> {
    let (created_at, archive) = row(tx, id)?;
    let revision = rows::head(tx, &TABLE, id.entity())?;
    let (_, stored) = load(tx, revision)?;
    let celebration = content::checked(id, revision, stored.content, archive)
        .map_err(|_| StorageError::RevisionIntegrity { id: revision })?;
    Ok(CelebrationRecord {
        celebration,
        created_at,
        edited_at: stored.created_at,
    })
}

/// Checks `details` by the domain's rules and returns its stored text.
fn text_of(
    id: CelebrationId,
    revision: RevisionId,
    details: &CelebrationDetails,
) -> Result<String, StorageError> {
    content::checked(id, revision, details.clone(), ArchiveState::Active)
        .map_err(StorageError::MassPlanRefused)?;
    content::encode(details).ok_or(StorageError::InvalidInput {
        field: "celebration",
        reason: "cannot be written",
    })
}

/// Inserts a Celebration and its creation revision.
pub(super) fn insert_celebration(
    tx: &Transaction<'_>,
    ids: &mut Sources,
    steps: &mut WriteSteps,
    details: &CelebrationDetails,
    at: Timestamp,
) -> Result<CelebrationRecord, StorageError> {
    let created = timestamp_text(at)?;
    let id = insert_entity(ids, steps, RecordKind::Celebration, |id, steps| {
        write(
            tx,
            steps,
            "INSERT INTO celebration (id, created_at) VALUES (?1, ?2)",
            params![id.to_string(), created],
        )
    })?;
    let celebration = CelebrationId::from_entity(id);
    // The rules do not read the revision, which is drawn at the insert.
    let text = text_of(celebration, RevisionId::from_entity(id), details)?;
    let link = Link::creation(id);
    rows::insert(tx, ids, steps, &TABLE, &link, &text, None, at)?;
    record(tx, celebration)
}

impl Core {
    pub(super) fn celebrations(&mut self) -> Result<CelebrationList, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        list(&tx)
    }
}

/// Every Celebration, as `tx` sees them.
pub(super) fn list(tx: &Transaction<'_>) -> Result<CelebrationList, StorageError> {
    let mut statement = tx
        .prepare("SELECT id, archived_at IS NOT NULL FROM celebration ORDER BY created_at, id")
        .map_err(map_error)?;
    let mut rows = statement.query([]).map_err(map_error)?;
    let mut list = CelebrationList {
        celebrations: Vec::new(),
        damaged: Vec::new(),
    };
    while let Some(row) = rows.next().map_err(map_error)? {
        let id: CelebrationId = row
            .get::<_, String>(0)
            .map_err(map_error)?
            .parse()
            .map_err(|_| StorageError::Sqlite("corrupt Celebration id".to_owned()))?;
        let archived = row.get(1).map_err(map_error)?;
        match record(tx, id) {
            Ok(celebration) => list.celebrations.push(celebration),
            Err(error @ StorageError::RevisionIntegrity { .. }) => {
                list.damaged.push(DamagedCelebration {
                    id,
                    error,
                    archived,
                    edited_at: rows::current_time(tx, &TABLE, id.entity()),
                });
            }
            Err(error) => return Err(error),
        }
    }
    Ok(list)
}

impl Core {
    pub(super) fn mass_planning(&mut self) -> Result<MassPlanningList, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        Ok(MassPlanningList {
            celebrations: list(&tx)?,
            plans: plan_read::list(&tx)?,
        })
    }

    pub(super) fn celebration(
        &mut self,
        id: CelebrationId,
    ) -> Result<CelebrationRecord, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        record(&tx, id)
    }

    pub(super) fn celebration_history(
        &mut self,
        id: CelebrationId,
    ) -> Result<Vec<PlanningHistoryEntry<CelebrationDetails>>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        row(&tx, id)?;
        rows::history(&tx, &TABLE, id.entity(), |revision| {
            load(&tx, revision).map(|(_, revision)| revision)
        })
    }

    pub(super) fn create_celebration(
        &mut self,
        details: CelebrationDetails,
    ) -> Result<CelebrationRecord, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let stored = insert_celebration(&tx, ids, &mut steps, &details, at)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }

    pub(super) fn save_celebration(
        &mut self,
        id: CelebrationId,
        details: CelebrationDetails,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> Result<CelebrationRecord, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        archive::require_active_celebration(&tx, id)?;
        rows::require_current(&tx, &TABLE, id.entity(), expected)?;
        match record(&tx, id) {
            Ok(current) if current.celebration.details() == &details => return Ok(current),
            // A current revision that cannot be read is written over.
            Ok(_) | Err(StorageError::RevisionIntegrity { .. }) => {}
            Err(error) => return Err(error),
        }
        let text = text_of(id, expected, &details)?;
        let link = Link::edit(id.entity(), expected, session);
        rows::insert(&tx, ids, &mut steps, &TABLE, &link, &text, None, at)?;
        let stored = record(&tx, id)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }

    pub(super) fn restore_celebration_revision(
        &mut self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> Result<CelebrationRecord, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let (id, source) = load(&tx, revision)?;
        archive::require_active_celebration(&tx, id)?;
        rows::require_current(&tx, &TABLE, id.entity(), expected)?;
        let text = text_of(id, expected, &source.content)?;
        let link = Link::restoration(id.entity(), expected, revision);
        rows::insert(&tx, ids, &mut steps, &TABLE, &link, &text, None, at)?;
        let stored = record(&tx, id)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }
}

/// Refuses a plan for a Celebration that is not stored.
pub(super) fn require_known(
    tx: &Transaction<'_>,
    id: CelebrationId,
) -> Result<CelebrationRecord, StorageError> {
    record(tx, id).map_err(|error| match error {
        StorageError::NotFound { kind, id } => StorageError::MissingReference { kind, id },
        other => other,
    })
}
