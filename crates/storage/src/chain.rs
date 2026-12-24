//! One linear revision chain per owner, shared by the revisioned Libraries.
//! Callers pass their own literal SQL.

use std::collections::HashMap;

use domain::identity::{EntityId, RevisionId, Timestamp};
use rusqlite::{Transaction, params};

use crate::{StorageError, map_error};

/// A stored value of the wrong type or encoding is `damaged`; a failed read,
/// such as a busy or unreadable file, stays what it is.
pub(crate) fn read_error(error: rusqlite::Error, damaged: StorageError) -> StorageError {
    match error {
        rusqlite::Error::InvalidColumnType(..)
        | rusqlite::Error::FromSqlConversionFailure(..)
        | rusqlite::Error::IntegralValueOutOfRange(..)
        | rusqlite::Error::Utf8Error(..) => damaged,
        other => map_error(other),
    }
}

/// The revision with no child. `sql` selects, for owner `?1`, at most two such
/// revision ids in order. A chain with no single head is damaged; with no
/// revision at all to name, it reports the owner's identity.
pub(crate) fn head(
    tx: &Transaction<'_>,
    sql: &'static str,
    owner: EntityId,
) -> Result<RevisionId, StorageError> {
    let unnamed = || StorageError::RevisionIntegrity {
        id: RevisionId::from_entity(owner),
    };
    let mut statement = tx.prepare(sql).map_err(map_error)?;
    let rows = statement
        .query_map(params![owner.to_string()], |row| row.get::<_, String>(0))
        .map_err(map_error)?;
    let mut heads = Vec::new();
    for row in rows {
        let id: RevisionId = row
            .map_err(|error| read_error(error, unnamed()))?
            .parse()
            .map_err(|_| unnamed())?;
        heads.push(id);
    }
    match heads.as_slice() {
        [only] => Ok(*only),
        [first, ..] => Err(StorageError::RevisionIntegrity { id: *first }),
        [] => Err(unnamed()),
    }
}

/// One revision's place in its chain, readable even when its content is not.
pub(crate) struct Link {
    pub(crate) id: RevisionId,
    parent: Option<RevisionId>,
    pub(crate) created_at: Option<Timestamp>,
}

/// Orders one owner's chain oldest first. `sql` selects `id, parent_id,
/// created_at` of the revisions of owner `?1`, by id. A second root, a branch,
/// a gap or a cycle is damage.
pub(crate) fn chain(
    tx: &Transaction<'_>,
    sql: &'static str,
    owner: EntityId,
) -> Result<Vec<Link>, StorageError> {
    let mut statement = tx.prepare(sql).map_err(map_error)?;
    let mut rows = statement
        .query(params![owner.to_string()])
        .map_err(map_error)?;
    let damaged = |id| StorageError::RevisionIntegrity { id };
    let unnamed = RevisionId::from_entity(owner);
    let mut links: Vec<Link> = Vec::new();
    while let Some(row) = rows.next().map_err(map_error)? {
        let id: RevisionId = row
            .get::<_, String>(0)
            .map_err(|error| read_error(error, damaged(unnamed)))?
            .parse()
            .map_err(|_| damaged(unnamed))?;
        let parent = row
            .get::<_, Option<String>>(1)
            .map_err(|error| read_error(error, damaged(id)))?
            .map(|parent| parent.parse().map_err(|_| damaged(id)))
            .transpose()?;
        // A bad time damages the revision, not the chain.
        let created_at = row
            .get::<_, String>(2)
            .ok()
            .and_then(|text| Timestamp::parse(&text).ok());
        links.push(Link {
            id,
            parent,
            created_at,
        });
    }
    let first = links.first().map_or(unnamed, |link| link.id);
    let total = links.len();
    // Children by parent; the root is the child of `None`.
    let mut children = HashMap::with_capacity(total);
    for link in links {
        if children.insert(link.parent, link).is_some() {
            return Err(damaged(first));
        }
    }
    let mut ordered = Vec::with_capacity(total);
    let mut parent = None;
    while let Some(link) = children.remove(&parent) {
        parent = Some(link.id);
        ordered.push(link);
    }
    if ordered.is_empty() || ordered.len() != total {
        return Err(damaged(first));
    }
    Ok(ordered)
}
