//! The revision rows the two kinds share: reading, verifying, ordering and
//! writing them. Each kind passes its own literal SQL.
//! The reusable Library entries use them too.

use domain::identity::{EntityId, HistorySessionId, RevisionId, Timestamp};
use domain::revisions::RevisionKind;
use domain::song_library::ArchiveState;
use rusqlite::{OptionalExtension, Transaction, params, params_from_iter};

use super::{PlanningHistoryEntry, PlanningRevision};
use crate::chain::{self, read_error};
use crate::parish_store::write::{WriteSteps, insert_entity, timestamp_text, write};
use crate::worker::Sources;
use crate::{RecordKind, StorageError, assets, map_error};

/// The statements of one kind's revision table. `?1` is the owner unless said
/// otherwise.
pub(crate) struct Table {
    /// At most two revision ids without a child, in order.
    pub(crate) head: &'static str,
    /// `id, parent_id, created_at` of every revision, by id.
    pub(crate) chain: &'static str,
    /// `owner, parent_id, kind, session_id, restored_from_id, content,
    /// content_sha256, created_at, title asset` of revision `?1`.
    pub(crate) load: &'static str,
    pub(crate) insert: &'static str,
    /// How many of the ten revision values `insert` takes.
    pub(crate) values: usize,
}

/// One verified row. Its content is still text.
pub(crate) struct Row {
    pub(crate) owner: EntityId,
    pub(crate) text: String,
    /// The picture the row keeps, for a plan.
    pub(crate) asset: Option<String>,
    parent: Option<RevisionId>,
    kind: RevisionKind,
    session: Option<HistorySessionId>,
    restored_from: Option<RevisionId>,
    pub(crate) created_at: Timestamp,
}

impl Row {
    pub(crate) fn revision<C>(self, content: C) -> PlanningRevision<C> {
        PlanningRevision {
            content,
            parent: self.parent,
            kind: self.kind,
            session: self.session,
            restored_from: self.restored_from,
            created_at: self.created_at,
        }
    }
}

/// Reads and verifies one revision row.
pub(crate) fn load(
    tx: &Transaction<'_>,
    table: &Table,
    id: RevisionId,
) -> Result<Row, StorageError> {
    let damaged = || StorageError::RevisionIntegrity { id };
    let row = tx
        .query_row(table.load, params![id.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, Option<String>>(8)?,
            ))
        })
        .optional()
        .map_err(|error| read_error(error, damaged()))?;
    let Some((owner, parent, kind, session, restored_from, text, sha256, created_at, asset)) = row
    else {
        return Err(StorageError::NotFound {
            kind: RecordKind::Revision,
            id: id.entity(),
        });
    };
    if assets::hash(text.as_bytes()).to_string() != sha256 {
        return Err(damaged());
    }
    let revision = |text: Option<String>| {
        text.map(|text| text.parse::<RevisionId>().map_err(|_| damaged()))
            .transpose()
    };
    Ok(Row {
        owner: EntityId::parse(&owner).map_err(|_| damaged())?,
        text,
        asset,
        parent: revision(parent)?,
        kind: RevisionKind::parse(&kind).ok_or_else(damaged)?,
        session: session
            .map(|session| session.parse().map_err(|_| damaged()))
            .transpose()?,
        restored_from: revision(restored_from)?,
        created_at: Timestamp::parse(&created_at).map_err(|_| damaged())?,
    })
}

/// The revision with no child.
pub(crate) fn head(
    tx: &Transaction<'_>,
    table: &Table,
    owner: EntityId,
) -> Result<RevisionId, StorageError> {
    chain::head(tx, table.head, owner)
}

/// The state an `archived_at` column spells; `None` when it cannot be read.
pub(crate) fn archive_state(text: Option<&str>) -> Option<ArchiveState> {
    match text {
        None => Some(ArchiveState::Active),
        Some(text) => Timestamp::parse(text).ok().map(ArchiveState::Archived),
    }
}

/// Refuses a write whose base is not the latest revision.
pub(crate) fn require_current(
    tx: &Transaction<'_>,
    table: &Table,
    owner: EntityId,
    expected: RevisionId,
) -> Result<(), StorageError> {
    let latest = head(tx, table, owner)?;
    if latest != expected {
        return Err(StorageError::StaleRevision {
            entity_latest: latest,
        });
    }
    Ok(())
}

/// The time of the current revision, for a record that cannot be read.
pub(crate) fn current_time(
    tx: &Transaction<'_>,
    table: &Table,
    owner: EntityId,
) -> Option<Timestamp> {
    let id = head(tx, table, owner).ok()?.to_string();
    let text = tx
        .query_row(table.load, params![id], |row| row.get::<_, String>(7))
        .ok()?;
    Timestamp::parse(&text).ok()
}

/// Every revision of one owner, oldest first; a damaged one keeps its place.
pub(crate) fn history<C>(
    tx: &Transaction<'_>,
    table: &Table,
    owner: EntityId,
    load: impl Fn(RevisionId) -> Result<PlanningRevision<C>, StorageError>,
) -> Result<Vec<PlanningHistoryEntry<C>>, StorageError> {
    let links = chain::chain(tx, table.chain, owner)?;
    let mut history = Vec::with_capacity(links.len());
    for link in links {
        let revision = match load(link.id) {
            Ok(revision) => Ok(revision),
            Err(error @ StorageError::RevisionIntegrity { .. }) => Err(error),
            Err(error) => return Err(error),
        };
        history.push(PlanningHistoryEntry {
            id: link.id,
            created_at: link.created_at,
            revision,
        });
    }
    Ok(history)
}

/// How a new revision links to its owner's chain.
pub(crate) struct Link {
    pub(crate) owner: EntityId,
    pub(crate) parent: Option<RevisionId>,
    pub(crate) kind: RevisionKind,
    pub(crate) session: Option<HistorySessionId>,
    pub(crate) restored_from: Option<RevisionId>,
}

impl Link {
    pub(crate) fn creation(owner: EntityId) -> Self {
        Self {
            owner,
            parent: None,
            kind: RevisionKind::Creation,
            session: None,
            restored_from: None,
        }
    }

    pub(crate) fn edit(owner: EntityId, parent: RevisionId, session: HistorySessionId) -> Self {
        Self {
            owner,
            parent: Some(parent),
            kind: RevisionKind::Edit,
            session: Some(session),
            restored_from: None,
        }
    }

    pub(crate) fn restoration(owner: EntityId, parent: RevisionId, from: RevisionId) -> Self {
        Self {
            owner,
            parent: Some(parent),
            kind: RevisionKind::Restoration,
            session: None,
            restored_from: Some(from),
        }
    }
}

/// Inserts one revision holding `text` and returns its identity.
#[allow(clippy::too_many_arguments)] // One row's values.
pub(crate) fn insert(
    tx: &Transaction<'_>,
    ids: &mut Sources,
    steps: &mut WriteSteps,
    table: &Table,
    link: &Link,
    text: &str,
    asset: Option<String>,
    at: Timestamp,
) -> Result<RevisionId, StorageError> {
    let created = timestamp_text(at)?;
    let sha256 = assets::hash(text.as_bytes()).to_string();
    let id = insert_entity(ids, steps, RecordKind::Revision, |id, steps| {
        let values = [
            Some(id.to_string()),
            Some(link.owner.to_string()),
            link.parent.map(|parent| parent.to_string()),
            Some(link.kind.as_str().to_owned()),
            link.session.map(|session| session.to_string()),
            link.restored_from.map(|from| from.to_string()),
            Some(text.to_owned()),
            Some(sha256.clone()),
            Some(created.clone()),
            asset.clone(),
        ];
        let values = params_from_iter(values.iter().take(table.values));
        write(tx, steps, table.insert, values)
    })?;
    Ok(RevisionId::from_entity(id))
}

/// Whether `sql` finds a row for `?1`.
pub(crate) fn exists(
    tx: &Transaction<'_>,
    sql: &'static str,
    id: &str,
) -> Result<bool, StorageError> {
    Ok(tx
        .query_row(sql, params![id], |_row| Ok(()))
        .optional()
        .map_err(map_error)?
        .is_some())
}
