//! What the two kinds of entry share: reading, writing, archiving and deleting.
//! Each kind passes its own literal SQL.
//!
//! All writes run through the shared fault-injecting `write` helper.

use std::collections::BTreeSet;
use std::fmt::Display;
use std::str::FromStr;

use domain::identity::{EntityId, HistorySessionId, ManagedAssetId, RevisionId, Timestamp};
use domain::reusable_content::{ReferenceKind, ReusableContentError};
use domain::song_library::ArchiveState;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use super::links::{self, EntryLink};
use super::{
    DamagedReusableEntry, EntryLinked, EntryUses, NamedContent, ReusableList, ReusableRecord,
};
use crate::chain::read_error;
use crate::mass_planning::rows::{self, Link, Table};
use crate::parish_store::write::{WriteSteps, insert_entity, timestamp_text, write};
use crate::worker::Core;
use crate::{PlanningHistoryEntry, PlanningRevision, RecordKind, StorageError, map_error};

/// The statements of one kind. `?1` is the entry unless said otherwise.
pub(crate) struct Statements {
    pub(super) revisions: Table,
    /// `id, archived_at IS NOT NULL` of every entry, in creation order.
    pub(super) list: &'static str,
    /// `created_at, archived_at`.
    pub(super) row: &'static str,
    /// `archived_at IS NOT NULL`.
    pub(super) is_archived: &'static str,
    /// `?2` is the creation time.
    pub(super) insert: &'static str,
    /// `?2` is the archive time, or null.
    pub(super) set_archived: &'static str,
    /// Removes the entry and every row it owns, in this order.
    pub(super) delete: &'static [&'static str],
}

/// One revision of a kind.
type Revision<K> = PlanningRevision<NamedContent<<K as Kind>::Content>>;

/// One revision and the entry it belongs to.
type Owned<K> = (<K as Kind>::Id, Revision<K>);

/// One kind of entry, as storage needs to know it.
pub(crate) trait Kind {
    type Id: Copy + Display + FromStr;
    type Content: Clone + PartialEq;
    type Entry;
    const RECORD: RecordKind;
    const STATEMENTS: Statements;

    fn id(entity: EntityId) -> Self::Id;

    fn entity(id: Self::Id) -> EntityId;

    fn link(id: Self::Id) -> EntryLink;

    /// The domain's entry, or why no entry can hold this state.
    fn build(
        id: Self::Id,
        state: NamedContent<Self::Content>,
        revision: RevisionId,
        archive: ArchiveState,
    ) -> Result<Self::Entry, ReusableContentError>;

    fn state(entry: &Self::Entry) -> NamedContent<Self::Content>;

    fn encode(state: &NamedContent<Self::Content>) -> Option<String>;

    fn decode(text: &str) -> Option<NamedContent<Self::Content>>;

    /// The managed images the content names.
    fn images(_content: &Self::Content) -> BTreeSet<ManagedAssetId> {
        BTreeSet::new()
    }

    /// Records, for one new revision, the images it names.
    fn keep_images(
        _tx: &Transaction<'_>,
        _steps: &mut WriteSteps,
        _revision: RevisionId,
        _content: &Self::Content,
    ) -> Result<(), StorageError> {
        Ok(())
    }
}

struct EntryRow {
    created_at: Timestamp,
    archived_at: Option<Timestamp>,
}

fn not_found<K: Kind>(id: K::Id) -> StorageError {
    StorageError::NotFound {
        kind: K::RECORD,
        id: K::entity(id),
    }
}

fn refused<K: Kind>(error: ReusableContentError) -> StorageError {
    match error {
        ReusableContentError::Archived => StorageError::Archived { kind: K::RECORD },
        other => StorageError::ReusableContentRefused(other),
    }
}

fn entry_row<K: Kind>(tx: &Transaction<'_>, id: K::Id) -> Result<EntryRow, StorageError> {
    // An unreadable row is reported against the latest revision.
    let damaged = || match rows::head(tx, &K::STATEMENTS.revisions, K::entity(id)) {
        Ok(id) => StorageError::RevisionIntegrity { id },
        Err(error) => error,
    };
    let row = tx
        .query_row(K::STATEMENTS.row, params![id.to_string()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .optional()
        .map_err(|error| read_error(error, damaged()))?;
    let (created_at, archived_at) = row.ok_or_else(|| not_found::<K>(id))?;
    let time = |text: &str| Timestamp::parse(text).map_err(|_| damaged());
    Ok(EntryRow {
        created_at: time(&created_at)?,
        archived_at: archived_at.as_deref().map(time).transpose()?,
    })
}

/// Reads and verifies one revision and names the entry it belongs to.
fn load<K: Kind>(tx: &Transaction<'_>, id: RevisionId) -> Result<Owned<K>, StorageError> {
    let damaged = || StorageError::RevisionIntegrity { id };
    let row = rows::load(tx, &K::STATEMENTS.revisions, id)?;
    let owner = K::id(row.owner);
    let state = K::decode(&row.text).ok_or_else(damaged)?;
    let built = K::build(owner, state.clone(), id, ArchiveState::Active).map_err(|_| damaged())?;
    // A state the domain would have changed was not written by this build.
    if K::state(&built) != state {
        return Err(damaged());
    }
    Ok((owner, row.revision(state)))
}

/// One entry in its current state.
pub(super) fn record<K: Kind>(
    tx: &Transaction<'_>,
    id: K::Id,
) -> Result<ReusableRecord<K::Entry>, StorageError> {
    let row = entry_row::<K>(tx, id)?;
    let revision = rows::head(tx, &K::STATEMENTS.revisions, K::entity(id))?;
    let (_, stored) = load::<K>(tx, revision)?;
    let archive = row
        .archived_at
        .map_or(ArchiveState::Active, ArchiveState::Archived);
    let entry = K::build(id, stored.content, revision, archive)
        .map_err(|_| StorageError::RevisionIntegrity { id: revision })?;
    Ok(ReusableRecord {
        entry,
        created_at: row.created_at,
        archived_at: row.archived_at,
        edited_at: stored.created_at,
    })
}

/// Refuses a write whose base is not the latest revision, or any write of
/// content to an archived entry.
pub(super) fn require_editable<K: Kind>(
    tx: &Transaction<'_>,
    id: K::Id,
    expected: RevisionId,
) -> Result<(), StorageError> {
    let row = entry_row::<K>(tx, id)?;
    rows::require_current(tx, &K::STATEMENTS.revisions, K::entity(id), expected)?;
    // Archiving moves no head, so a base may be older than the archive.
    if row.archived_at.is_some() {
        return Err(StorageError::Archived { kind: K::RECORD });
    }
    Ok(())
}

/// The state as the domain keeps it.
fn normalized<K: Kind>(
    id: K::Id,
    state: NamedContent<K::Content>,
) -> Result<NamedContent<K::Content>, StorageError> {
    // Any revision will do: the rules checked do not read it.
    let any = RevisionId::from_entity(K::entity(id));
    let entry = K::build(id, state, any, ArchiveState::Active).map_err(refused::<K>)?;
    Ok(K::state(&entry))
}

/// An image that `held` does not already name must be stored.
fn require_images<K: Kind>(
    tx: &Transaction<'_>,
    content: &K::Content,
    held: &BTreeSet<ManagedAssetId>,
) -> Result<(), StorageError> {
    for id in K::images(content).difference(held) {
        let sql = "SELECT 1 FROM managed_asset WHERE id = ?1";
        if !rows::exists(tx, sql, &id.to_string())? {
            return Err(StorageError::MissingReference {
                kind: RecordKind::ManagedAsset,
                id: id.entity(),
            });
        }
    }
    Ok(())
}

/// Inserts one revision and the rows of its images.
fn insert_revision<K: Kind>(
    tx: &Transaction<'_>,
    ids: &mut crate::worker::Sources,
    steps: &mut WriteSteps,
    link: &Link,
    state: &NamedContent<K::Content>,
    at: Timestamp,
) -> Result<RevisionId, StorageError> {
    let text = K::encode(state).ok_or(StorageError::InvalidInput {
        field: "entry",
        reason: "cannot be written",
    })?;
    let table = &K::STATEMENTS.revisions;
    let revision = rows::insert(tx, ids, steps, table, link, &text, None, at)?;
    K::keep_images(tx, steps, revision, &state.content)?;
    Ok(revision)
}

/// Writes what `change` makes of the current state over `expected` and returns
/// the entry's revision. An unchanged state writes none.
#[allow(clippy::too_many_arguments)] // The parts of one write.
pub(super) fn revise<K: Kind>(
    tx: &Transaction<'_>,
    ids: &mut crate::worker::Sources,
    steps: &mut WriteSteps,
    id: K::Id,
    session: HistorySessionId,
    expected: RevisionId,
    change: impl FnOnce(NamedContent<K::Content>) -> NamedContent<K::Content>,
    at: Timestamp,
) -> Result<RevisionId, StorageError> {
    require_editable::<K>(tx, id, expected)?;
    let current = record::<K>(tx, id)?;
    let state = normalized::<K>(id, change(K::state(&current.entry)))?;
    let before = K::state(&current.entry);
    if before == state {
        return Ok(expected);
    }
    require_images::<K>(tx, &state.content, &K::images(&before.content))?;
    let link = Link::edit(K::entity(id), expected, session);
    insert_revision::<K>(tx, ids, steps, &link, &state, at)
}

/// The content a promotion writes to an entry, and what it was based on.
pub(crate) struct EntryEdit<K, C> {
    pub(crate) id: K,
    pub(crate) session: HistorySessionId,
    pub(crate) expected: RevisionId,
    pub(crate) content: C,
}

/// Saves promoted content inside the plan's transaction and returns the
/// entry's revision that holds it. A newer entry is told apart from a newer
/// plan.
pub(crate) fn promote_entry<K: Kind>(
    tx: &Transaction<'_>,
    ids: &mut crate::worker::Sources,
    steps: &mut WriteSteps,
    edit: EntryEdit<K::Id, K::Content>,
    at: Timestamp,
) -> Result<RevisionId, StorageError> {
    let EntryEdit {
        id,
        session,
        expected,
        content,
    } = edit;
    revise::<K>(
        tx,
        ids,
        steps,
        id,
        session,
        expected,
        |state| NamedContent { content, ..state },
        at,
    )
    .map_err(|error| match error {
        StorageError::StaleRevision { entity_latest } => StorageError::StaleEntryRevision {
            entry_latest: entity_latest,
        },
        other => other,
    })
}

impl Core {
    /// Reads every entry of a kind; a damaged one is listed apart and hides no
    /// other.
    pub(super) fn reusable_entries<K: Kind>(
        &mut self,
    ) -> Result<ReusableList<K::Entry, K::Id>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        let mut statement = tx.prepare(K::STATEMENTS.list).map_err(map_error)?;
        let mut found = statement.query([]).map_err(map_error)?;
        let mut list = ReusableList {
            entries: Vec::new(),
            damaged: Vec::new(),
        };
        while let Some(row) = found.next().map_err(map_error)? {
            let id: K::Id = row
                .get::<_, String>(0)
                .map_err(map_error)?
                .parse()
                .map_err(|_| StorageError::Sqlite("corrupt Library entry id".to_owned()))?;
            let is_archived = row.get::<_, bool>(1).map_err(map_error)?;
            match record::<K>(&tx, id) {
                Ok(entry) => list.entries.push(entry),
                Err(error @ StorageError::RevisionIntegrity { .. }) => {
                    let table = &K::STATEMENTS.revisions;
                    list.damaged.push(DamagedReusableEntry {
                        id,
                        error,
                        is_archived,
                        edited_at: rows::current_time(&tx, table, K::entity(id)),
                    });
                }
                Err(error) => return Err(error),
            }
        }
        Ok(list)
    }

    pub(super) fn reusable_entry<K: Kind>(
        &mut self,
        id: K::Id,
    ) -> Result<ReusableRecord<K::Entry>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        record::<K>(&tx, id)
    }

    pub(super) fn reusable_revision<K: Kind>(
        &mut self,
        revision: RevisionId,
    ) -> Result<Owned<K>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        load::<K>(&tx, revision)
    }

    /// One entry's revisions, oldest first; a damaged one keeps its place.
    pub(super) fn reusable_history<K: Kind>(
        &mut self,
        id: K::Id,
    ) -> Result<Vec<PlanningHistoryEntry<NamedContent<K::Content>>>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        entry_row::<K>(&tx, id)?;
        rows::history(&tx, &K::STATEMENTS.revisions, K::entity(id), |revision| {
            load::<K>(&tx, revision).map(|(_, revision)| revision)
        })
    }

    /// Creates an entry with its creation revision.
    pub(super) fn create_reusable_entry<K: Kind>(
        &mut self,
        state: NamedContent<K::Content>,
    ) -> Result<ReusableRecord<K::Entry>, StorageError> {
        let at = self.timestamp();
        let created = timestamp_text(at)?;
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        // Any identity will do: the rules checked do not read it.
        let any = K::id(EntityId::from_random_bytes([0; 16]));
        let state = normalized::<K>(any, state)?;
        require_images::<K>(&tx, &state.content, &BTreeSet::new())?;
        let id = insert_entity(ids, &mut steps, K::RECORD, |id, steps| {
            let values = params![id.to_string(), created];
            write(&tx, steps, K::STATEMENTS.insert, values)
        })?;
        insert_revision::<K>(&tx, ids, &mut steps, &Link::creation(id), &state, at)?;
        let stored = record::<K>(&tx, K::id(id))?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }

    /// Saves what `change` makes of the current state over `expected`. An
    /// unchanged state writes no revision.
    pub(super) fn change_reusable_entry<K: Kind>(
        &mut self,
        id: K::Id,
        session: HistorySessionId,
        expected: RevisionId,
        change: impl FnOnce(NamedContent<K::Content>) -> NamedContent<K::Content>,
    ) -> Result<ReusableRecord<K::Entry>, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        revise::<K>(&tx, ids, &mut steps, id, session, expected, change, at)?;
        let stored = record::<K>(&tx, id)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }

    /// Saves an earlier revision's state as a new revision over `expected`.
    /// The current state need not be readable, so this also recovers an entry
    /// whose latest revision is damaged.
    pub(super) fn restore_reusable_revision<K: Kind>(
        &mut self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> Result<ReusableRecord<K::Entry>, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let (id, source) = load::<K>(&tx, revision)?;
        require_editable::<K>(&tx, id, expected)?;
        // A damaged current revision holds no image the new one may keep.
        let held = match load::<K>(&tx, expected) {
            Ok((_, current)) => K::images(&current.content.content),
            Err(StorageError::RevisionIntegrity { .. }) => BTreeSet::new(),
            Err(error) => return Err(error),
        };
        require_images::<K>(&tx, &source.content.content, &held)?;
        let link = Link::restoration(K::entity(id), expected, revision);
        insert_revision::<K>(&tx, ids, &mut steps, &link, &source.content, at)?;
        let stored = record::<K>(&tx, id)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }

    /// Archives or restores an entry. The content is not read, so a damaged
    /// entry can still be put away.
    pub(super) fn set_reusable_archived<K: Kind>(
        &mut self,
        id: K::Id,
        archive: bool,
    ) -> Result<(), StorageError> {
        let at = timestamp_text(self.timestamp())?;
        let (conn, _ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let kind = K::RECORD;
        match (is_archived::<K>(&tx, id)?, archive) {
            (true, true) => return Err(StorageError::AlreadyArchived { kind }),
            (false, false) => return Err(StorageError::NotArchived { kind }),
            _ => {}
        }
        let values = params![id.to_string(), archive.then_some(at)];
        write(&tx, &mut steps, K::STATEMENTS.set_archived, values)?;
        tx.commit().map_err(map_error)
    }

    /// Permanently deletes an archived entry that nothing links in any
    /// revision. The content is not read, so a damaged entry can be deleted.
    pub(super) fn delete_reusable_entry<K: Kind>(&mut self, id: K::Id) -> Result<(), StorageError> {
        let (conn, _ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        if !is_archived::<K>(&tx, id)? {
            return Err(StorageError::NotArchived { kind: K::RECORD });
        }
        let references = links::references(&tx, K::link(id))?;
        if !references.is_empty() {
            return Err(refused::<K>(ReusableContentError::Referenced(references)));
        }
        let key = id.to_string();
        for sql in K::STATEMENTS.delete {
            write(&tx, &mut steps, sql, params![key])?;
        }
        tx.commit().map_err(map_error)
    }

    /// The kinds of record that link the entry in any revision, which is what
    /// refuses its deletion.
    pub(super) fn reusable_entry_references<K: Kind>(
        &mut self,
        id: K::Id,
    ) -> Result<Vec<ReferenceKind>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        is_archived::<K>(&tx, id)?;
        links::references(&tx, K::link(id))
    }

    /// [`EntryLinked`] of each of `ids`, in their order, read at once.
    pub(super) fn reusable_entries_linked<K: Kind>(
        &mut self,
        ids: &[K::Id],
    ) -> Result<Vec<EntryLinked>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        let linked = ids
            .iter()
            .map(|id| {
                let now = links::uses(&tx, K::link(*id))?;
                let ever = now.mass_plans + now.mass_templates > 0
                    || !links::references(&tx, K::link(*id))?.is_empty();
                Ok(EntryLinked { now, ever })
            })
            .collect::<Result<Vec<_>, StorageError>>()?;
        Ok(linked)
    }

    pub(super) fn reusable_entry_uses<K: Kind>(
        &mut self,
        id: K::Id,
    ) -> Result<EntryUses, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        is_archived::<K>(&tx, id)?;
        links::uses(&tx, K::link(id))
    }
}

/// Whether the entry is archived, or `NotFound`.
fn is_archived<K: Kind>(tx: &Transaction<'_>, id: K::Id) -> Result<bool, StorageError> {
    tx.query_row(K::STATEMENTS.is_archived, params![id.to_string()], |row| {
        row.get(0)
    })
    .optional()
    .map_err(map_error)?
    .ok_or_else(|| not_found::<K>(id))
}
