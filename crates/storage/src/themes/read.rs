//! Reading Themes: the current state, the parish default and history.
//!
//! Every read re-hashes and strictly decodes the revision; anything that does
//! not check out is `RevisionIntegrity`, never repaired.

use std::collections::HashMap;

use domain::identity::{ManagedAssetId, RevisionId, ThemeId, Timestamp};
use domain::revisions::RevisionKind;
use domain::themes::{Background, Theme};
use rusqlite::{OptionalExtension, Transaction, params};

use super::{DamagedTheme, ThemeList, ThemeRecord, ThemeRevision, content};
use crate::parish_store::read_asset_row;
use crate::worker::Core;
use crate::{RecordKind, StorageError, assets, map_error};

/// The columns of one Theme row.
pub(super) struct ThemeRow {
    pub(super) created_at: Timestamp,
    pub(super) archived_at: Option<Timestamp>,
    pub(super) is_parish_default: bool,
}

pub(super) fn not_found(id: ThemeId) -> StorageError {
    StorageError::NotFound {
        kind: RecordKind::Theme,
        id: id.entity(),
    }
}

pub(super) fn theme_row(tx: &Transaction<'_>, id: ThemeId) -> Result<ThemeRow, StorageError> {
    let row = tx
        .query_row(
            "SELECT created_at, archived_at, is_parish_default FROM theme WHERE id = ?1",
            params![id.to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        )
        .optional()
        .map_err(map_error)?;
    let (created_at, archived_at, is_parish_default) = row.ok_or_else(|| not_found(id))?;
    let time = |text: &str| {
        Timestamp::parse(text).map_err(|_| StorageError::Sqlite("corrupt theme time".to_owned()))
    };
    Ok(ThemeRow {
        created_at: time(&created_at)?,
        archived_at: archived_at.as_deref().map(time).transpose()?,
        is_parish_default,
    })
}

/// The revision with no child. A Theme whose chain has no single head is
/// damaged; with no revision at all to name, it reports its own identity.
pub(super) fn head(tx: &Transaction<'_>, theme: ThemeId) -> Result<RevisionId, StorageError> {
    let unnamed = || StorageError::RevisionIntegrity {
        id: RevisionId::from_entity(theme.entity()),
    };
    let mut statement = tx
        .prepare(
            "SELECT id FROM theme_revision WHERE theme_id = ?1 AND NOT EXISTS \
             (SELECT 1 FROM theme_revision child WHERE child.parent_id = theme_revision.id) \
             ORDER BY id LIMIT 2",
        )
        .map_err(map_error)?;
    let rows = statement
        .query_map(params![theme.to_string()], |row| row.get::<_, String>(0))
        .map_err(map_error)?;
    let mut heads = Vec::new();
    for row in rows {
        let id: RevisionId = row.map_err(map_error)?.parse().map_err(|_| unnamed())?;
        heads.push(id);
    }
    match heads.as_slice() {
        [only] => Ok(*only),
        [first, ..] => Err(StorageError::RevisionIntegrity { id: *first }),
        [] => Err(unnamed()),
    }
}

/// Reads, verifies and decodes one revision.
pub(super) fn load(tx: &Transaction<'_>, id: RevisionId) -> Result<ThemeRevision, StorageError> {
    let damaged = || StorageError::RevisionIntegrity { id };
    let row = tx
        .query_row(
            "SELECT theme_id, parent_id, kind, restored_from_id, content, content_sha256, \
             background_asset_id, created_at FROM theme_revision WHERE id = ?1",
            params![id.to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, String>(7)?,
                ))
            },
        )
        .optional()
        .map_err(|error| match error {
            // A value of the wrong type or encoding is damage, not a failed read.
            rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::FromSqlConversionFailure(..) => damaged(),
            other => map_error(other),
        })?;
    let Some((theme, parent, kind, restored_from, text, sha256, asset, created_at)) = row else {
        return Err(StorageError::NotFound {
            kind: RecordKind::Revision,
            id: id.entity(),
        });
    };
    let revision = |text: Option<String>| {
        text.map(|text| text.parse::<RevisionId>().map_err(|_| damaged()))
            .transpose()
    };
    if assets::hash(text.as_bytes()).to_string() != sha256 {
        return Err(damaged());
    }
    let (name, settings) = content::decode(&text).ok_or_else(damaged)?;
    let pictured = match settings.background() {
        Background::Image { asset, .. } => Some(asset.to_string()),
        Background::Solid(_) => None,
    };
    if pictured != asset {
        return Err(damaged());
    }
    let theme: ThemeId = theme.parse().map_err(|_| damaged())?;
    let theme = Theme::new(theme, &name, settings, id).map_err(|_| damaged())?;
    // `Theme::new` trims, and only the trimmed name is canonical.
    if theme.name() != name {
        return Err(damaged());
    }
    Ok(ThemeRevision {
        theme,
        parent: revision(parent)?,
        kind: RevisionKind::parse(&kind).ok_or_else(damaged)?,
        restored_from: revision(restored_from)?,
        created_at: Timestamp::parse(&created_at).map_err(|_| damaged())?,
    })
}

/// One Theme in its current state.
pub(super) fn record(tx: &Transaction<'_>, id: ThemeId) -> Result<ThemeRecord, StorageError> {
    let row = theme_row(tx, id)?;
    let revision = head(tx, id)?;
    let theme = load(tx, revision)?.theme;
    let background = match theme.settings().background() {
        Background::Image { asset, .. } => Some(
            read_asset_row(tx, *asset)?.ok_or(StorageError::RevisionIntegrity { id: revision })?,
        ),
        Background::Solid(_) => None,
    };
    Ok(ThemeRecord {
        theme,
        background,
        created_at: row.created_at,
        archived_at: row.archived_at,
        is_parish_default: row.is_parish_default,
    })
}

pub(super) fn has_asset(tx: &Transaction<'_>, id: ManagedAssetId) -> Result<bool, StorageError> {
    Ok(read_asset_row(tx, id)?.is_some())
}

/// Orders one Theme's chain oldest first. A second root, a branch, a gap or a
/// cycle is damage.
fn chain(tx: &Transaction<'_>, theme: ThemeId) -> Result<Vec<ThemeRevision>, StorageError> {
    let mut statement = tx
        .prepare("SELECT id FROM theme_revision WHERE theme_id = ?1 ORDER BY id")
        .map_err(map_error)?;
    let rows = statement
        .query_map(params![theme.to_string()], |row| row.get::<_, String>(0))
        .map_err(map_error)?;
    let damaged = |id| StorageError::RevisionIntegrity { id };
    let unnamed = RevisionId::from_entity(theme.entity());
    let mut revisions = Vec::new();
    for row in rows {
        let id = row
            .map_err(map_error)?
            .parse()
            .map_err(|_| damaged(unnamed))?;
        revisions.push(load(tx, id)?);
    }
    let first = revisions
        .first()
        .map_or(unnamed, |revision| revision.theme.revision());
    let total = revisions.len();
    // Children by parent; the root is the child of `None`.
    let mut children = HashMap::with_capacity(total);
    for revision in revisions {
        if children.insert(revision.parent, revision).is_some() {
            return Err(damaged(first));
        }
    }
    let mut ordered = Vec::with_capacity(total);
    let mut parent = None;
    while let Some(revision) = children.remove(&parent) {
        parent = Some(revision.theme.revision());
        ordered.push(revision);
    }
    if ordered.is_empty() || ordered.len() != total {
        return Err(damaged(first));
    }
    Ok(ordered)
}

impl Core {
    /// Reads every Theme; a damaged one is listed apart and hides no other.
    pub(crate) fn themes(&mut self) -> Result<ThemeList, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        let mut statement = tx
            .prepare("SELECT id FROM theme ORDER BY created_at, id")
            .map_err(map_error)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(map_error)?;
        let mut list = ThemeList {
            themes: Vec::new(),
            damaged: Vec::new(),
        };
        for row in rows {
            let id: ThemeId = row
                .map_err(map_error)?
                .parse()
                .map_err(|_| StorageError::Sqlite("corrupt theme id".to_owned()))?;
            match record(&tx, id) {
                Ok(theme) => list.themes.push(theme),
                Err(error @ StorageError::RevisionIntegrity { .. }) => {
                    list.damaged.push(DamagedTheme {
                        id,
                        error,
                        is_parish_default: theme_row(&tx, id)?.is_parish_default,
                    });
                }
                Err(error) => return Err(error),
            }
        }
        Ok(list)
    }

    /// Reads one Theme or reports `NotFound`.
    pub(crate) fn theme(&mut self, id: ThemeId) -> Result<ThemeRecord, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        record(&tx, id)
    }

    /// The parish default; `None` is Ordo Black.
    pub(crate) fn default_theme(&mut self) -> Result<Option<ThemeRecord>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        let id = tx
            .query_row(
                "SELECT id FROM theme WHERE is_parish_default = 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(map_error)?;
        let Some(id) = id else {
            return Ok(None);
        };
        let id: ThemeId = id
            .parse()
            .map_err(|_| StorageError::Sqlite("corrupt theme id".to_owned()))?;
        record(&tx, id).map(Some)
    }

    /// One Theme's revisions, oldest first.
    pub(crate) fn theme_history(
        &mut self,
        id: ThemeId,
    ) -> Result<Vec<ThemeRevision>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        theme_row(&tx, id)?;
        chain(&tx, id)
    }
}
