//! Writing Themes: create, save, rename, restore, the default and archive.
//!
//! All SQL is a literal with parameters, run through the shared
//! fault-injecting `write` helper.

use domain::identity::{EntityId, ManagedAssetId, RevisionId, ThemeId, Timestamp};
use domain::revisions::RevisionKind;
use domain::themes::{Background, Theme, ThemeError, ThemeSettings, ordo_black};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use super::read::{has_asset, head, load, not_found, record, theme_row};
use super::{NewTheme, ThemeRecord, content};
use crate::assets::{self, AssetLayout};
use crate::parish_store::write::{
    MAX_ID_ATTEMPTS, WriteSteps, insert_entity, timestamp_text, write,
};
use crate::parish_store::{AssetUpload, ManagedAssetRecord};
use crate::worker::{AssetWriteParts, Core, Sources};
use crate::{ContentHash, RecordKind, StorageError, map_error};

/// The state one new revision records.
struct Draft {
    theme: Theme,
    parent: Option<RevisionId>,
    kind: RevisionKind,
    restored_from: Option<RevisionId>,
}

/// What a write is given inside its transaction to describe its revision.
struct Scope<'a, 'tx> {
    tx: &'a Transaction<'tx>,
    ids: &'a mut Sources,
    steps: &'a mut WriteSteps,
    /// The identity the new revision must take.
    revision: RevisionId,
    /// The identity the new picture will have, when there is one.
    picture: Option<ManagedAssetId>,
}

impl Scope<'_, '_> {
    /// `settings` over the new picture, when there is one.
    fn pictured(&self, settings: ThemeSettings) -> Result<ThemeSettings, StorageError> {
        let Some(picture) = self.picture else {
            return Ok(settings);
        };
        match settings.background() {
            Background::Image {
                focal,
                overlay,
                fallback,
                ..
            } => {
                let background = Background::Image {
                    asset: picture,
                    focal: *focal,
                    overlay: *overlay,
                    fallback: *fallback,
                };
                Ok(settings.with_background(background))
            }
            Background::Solid(_) => Err(StorageError::InvalidInput {
                field: "background",
                reason: "not an image",
            }),
        }
    }
}

fn theme_error(error: ThemeError) -> StorageError {
    match error {
        ThemeError::Protected | ThemeError::ReservedIdentity => StorageError::ProtectedTheme,
        ThemeError::BlankName => StorageError::InvalidInput {
            field: "name",
            reason: "blank",
        },
        _ => StorageError::InvalidInput {
            field: "theme",
            reason: "refused",
        },
    }
}

/// Refuses a change to Ordo Black by the domain's own rule.
fn check_stored(id: ThemeId) -> Result<(), StorageError> {
    let built_in = ordo_black();
    if id == built_in.id() {
        built_in.check_archive().map_err(theme_error)?;
    }
    Ok(())
}

/// Refuses a write whose base is not the Theme's latest revision.
fn require_current(
    tx: &Transaction<'_>,
    id: ThemeId,
    expected: RevisionId,
) -> Result<(), StorageError> {
    theme_row(tx, id)?;
    let latest = head(tx, id)?;
    if latest != expected {
        return Err(StorageError::StaleRevision {
            entity_latest: latest,
        });
    }
    Ok(())
}

/// Validates a picture before any statement runs or any byte is hashed.
fn validate_upload(upload: &AssetUpload) -> Result<(), StorageError> {
    let refused = |field, reason| Err(StorageError::InvalidInput { field, reason });
    if !matches!(upload.media_type.as_str(), "image/png" | "image/jpeg") {
        return refused("media_type", "unsupported");
    }
    if upload.bytes.is_empty() {
        return refused("background", "empty");
    }
    if i64::try_from(upload.bytes.len()).is_err() {
        return refused("background", "too large");
    }
    Ok(())
}

/// Draws an asset identity whose row and file are both absent.
fn draw_asset_id(
    tx: &Transaction<'_>,
    ids: &mut Sources,
    layout: &AssetLayout,
) -> Result<EntityId, StorageError> {
    for _ in 0..MAX_ID_ATTEMPTS {
        let id = EntityId::from_random_bytes(ids.next_bytes());
        if !has_asset(tx, ManagedAssetId::from_entity(id))? && !assets::file_exists(layout, id)? {
            return Ok(id);
        }
    }
    Err(StorageError::IdentityExhausted {
        kind: RecordKind::ManagedAsset,
    })
}

/// Draws an unused revision identity; the content needs it before the insert.
fn draw_revision_id(tx: &Transaction<'_>, ids: &mut Sources) -> Result<RevisionId, StorageError> {
    for _ in 0..MAX_ID_ATTEMPTS {
        let id = RevisionId::from_entity(EntityId::from_random_bytes(ids.next_bytes()));
        let taken = tx
            .query_row(
                "SELECT 1 FROM theme_revision WHERE id = ?1",
                params![id.to_string()],
                |_row| Ok(()),
            )
            .optional()
            .map_err(map_error)?
            .is_some();
        if !taken {
            return Ok(id);
        }
    }
    Err(StorageError::IdentityExhausted {
        kind: RecordKind::Revision,
    })
}

fn insert_asset_row(
    tx: &Transaction<'_>,
    steps: &mut WriteSteps,
    asset: &ManagedAssetRecord,
    created: &str,
) -> Result<(), StorageError> {
    let byte_len = i64::try_from(asset.byte_len).map_err(|_| StorageError::InvalidInput {
        field: "background",
        reason: "too large",
    })?;
    write(
        tx,
        steps,
        "INSERT INTO managed_asset (id, sha256, byte_len, media_type, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            asset.id.to_string(),
            asset.sha256.to_string(),
            byte_len,
            asset.media_type,
            created
        ],
    )?;
    Ok(())
}

fn insert_revision_row(
    tx: &Transaction<'_>,
    steps: &mut WriteSteps,
    draft: &Draft,
    created: &str,
) -> Result<(), StorageError> {
    let theme = &draft.theme;
    let text =
        content::encode(theme.name(), theme.settings()).ok_or(StorageError::InvalidInput {
            field: "theme",
            reason: "cannot be written",
        })?;
    let asset = match theme.settings().background() {
        Background::Image { asset, .. } => Some(asset.to_string()),
        Background::Solid(_) => None,
    };
    write(
        tx,
        steps,
        "INSERT INTO theme_revision (id, theme_id, parent_id, kind, restored_from_id, content, \
         content_sha256, background_asset_id, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            theme.revision().to_string(),
            theme.id().to_string(),
            draft.parent.map(|parent| parent.to_string()),
            draft.kind.as_str(),
            draft.restored_from.map(|from| from.to_string()),
            text,
            assets::hash(text.as_bytes()).to_string(),
            asset,
            created
        ],
    )?;
    Ok(())
}

/// Commits one revision, and its new picture, or nothing.
///
/// Order: validate and hash the picture, open the immediate transaction, draw
/// the identities, let `describe` check and build the revision, stage and sync
/// the file, insert the rows, read the result back, commit. Any failure from
/// the file write onward removes the file, and the dropped transaction rolls
/// the rows back. When `describe` returns `None` nothing changed and nothing
/// is written.
fn commit_revision(
    parts: AssetWriteParts<'_>,
    at: Timestamp,
    upload: Option<AssetUpload>,
    describe: impl FnOnce(Scope<'_, '_>) -> Result<Result<Draft, Box<ThemeRecord>>, StorageError>,
) -> Result<ThemeRecord, StorageError> {
    let AssetWriteParts {
        conn,
        ids,
        fault,
        layout,
        asset_fault,
    } = parts;
    if let Some(upload) = &upload {
        validate_upload(upload)?;
    }
    let created = timestamp_text(at)?;
    let hashed: Option<(AssetUpload, ContentHash)> = upload.map(|upload| {
        let sha256 = assets::hash(&upload.bytes);
        (upload, sha256)
    });
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(map_error)?;
    let mut steps = WriteSteps::new(fault);
    let picture = match &hashed {
        Some(_) => Some(ManagedAssetId::from_entity(draw_asset_id(
            &tx, ids, layout,
        )?)),
        None => None,
    };
    let revision = draw_revision_id(&tx, ids)?;
    let draft = match describe(Scope {
        tx: &tx,
        ids,
        steps: &mut steps,
        revision,
        picture,
    })? {
        Ok(draft) => draft,
        Err(unchanged) => return Ok(*unchanged),
    };
    // A picture that is not being written now must already be stored.
    if picture.is_none()
        && let Background::Image { asset, .. } = draft.theme.settings().background()
        && !has_asset(&tx, *asset)?
    {
        return Err(StorageError::NotFound {
            kind: RecordKind::ManagedAsset,
            id: asset.entity(),
        });
    }

    let written = picture.map(|picture| picture.entity());
    let outcome = (|| {
        if let (Some((upload, sha256)), Some(id)) = (hashed, picture) {
            let fail_midway = std::mem::take(asset_fault);
            assets::write_file(layout, id.entity(), &upload.bytes, fail_midway)?;
            let asset = ManagedAssetRecord {
                id,
                sha256,
                byte_len: u64::try_from(upload.bytes.len()).map_err(|_| {
                    StorageError::InvalidInput {
                        field: "background",
                        reason: "too large",
                    }
                })?,
                media_type: upload.media_type,
                created_at: at,
            };
            insert_asset_row(&tx, &mut steps, &asset, &created)?;
        }
        insert_revision_row(&tx, &mut steps, &draft, &created)?;
        record(&tx, draft.theme.id())
    })();
    let stored = match outcome {
        Ok(stored) => stored,
        Err(error) => {
            if let Some(asset) = written {
                assets::remove_files(layout, asset);
            }
            return Err(error);
        }
    };
    if let Err(error) = tx.commit() {
        let error = map_error(error);
        match written {
            Some(asset) => after_failed_commit(conn, layout, asset, revision, error)?,
            None => return Err(error),
        }
    }
    Ok(stored)
}

/// Settles a commit that reported `error`, which can still mean it landed.
/// `Ok` when both rows are there, so the caller has its Theme and a retry does
/// not make a second one. Keeps the file when its row is there, or when that
/// cannot be checked: an unreferenced file is quarantined on the next open, a
/// referenced missing file is a loss.
fn after_failed_commit(
    conn: &Connection,
    layout: &AssetLayout,
    asset_id: EntityId,
    revision: RevisionId,
    error: StorageError,
) -> Result<(), StorageError> {
    let landed = conn
        .query_row(
            "SELECT 1 FROM managed_asset WHERE id = ?1",
            params![asset_id.to_string()],
            |_row| Ok(()),
        )
        .optional();
    if matches!(landed, Ok(None)) {
        assets::remove_files(layout, asset_id);
        return Err(error);
    }
    let row = conn
        .query_row(
            "SELECT 1 FROM theme_revision WHERE id = ?1 AND background_asset_id = ?2",
            params![revision.to_string(), asset_id.to_string()],
            |_row| Ok(()),
        )
        .optional();
    if matches!((landed, row), (Ok(Some(())), Ok(Some(())))) {
        Ok(())
    } else {
        Err(error)
    }
}

/// Sets or clears `archived_at`. The content is not read, so a damaged Theme
/// can still be put away.
fn change_archive(
    conn: &mut Connection,
    fault: &mut Option<usize>,
    id: ThemeId,
    at: Option<String>,
) -> Result<(), StorageError> {
    check_stored(id)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(map_error)?;
    let mut steps = WriteSteps::new(fault);
    let row = theme_row(&tx, id)?;
    let kind = RecordKind::Theme;
    match &at {
        Some(_) if row.archived_at.is_some() => {
            return Err(StorageError::AlreadyArchived { kind });
        }
        Some(_) if row.is_parish_default => return Err(StorageError::ParishDefaultTheme),
        None if row.archived_at.is_none() => return Err(StorageError::NotArchived { kind }),
        _ => {}
    }
    write(
        &tx,
        &mut steps,
        "UPDATE theme SET archived_at = ?2 WHERE id = ?1",
        params![id.to_string(), at],
    )?;
    tx.commit().map_err(map_error)
}

impl Core {
    /// Creates a Theme with its creation revision and any new picture.
    pub(crate) fn create_theme(&mut self, theme: NewTheme) -> Result<ThemeRecord, StorageError> {
        let at = self.timestamp();
        let created = timestamp_text(at)?;
        let NewTheme {
            name,
            settings,
            background,
        } = theme;
        commit_revision(self.asset_write_parts()?, at, background, |scope| {
            let settings = scope.pictured(settings)?;
            let id = insert_entity(scope.ids, scope.steps, RecordKind::Theme, |id, steps| {
                write(
                    scope.tx,
                    steps,
                    "INSERT INTO theme (id, created_at) VALUES (?1, ?2)",
                    params![id.to_string(), created],
                )
            })?;
            let theme = Theme::new(ThemeId::from_entity(id), &name, settings, scope.revision)
                .map_err(theme_error)?;
            Ok(Ok(Draft {
                theme,
                parent: None,
                kind: RevisionKind::Creation,
                restored_from: None,
            }))
        })
    }

    /// Saves new settings, and any new picture, over `expected`.
    pub(crate) fn save_theme(
        &mut self,
        id: ThemeId,
        settings: ThemeSettings,
        background: Option<AssetUpload>,
        expected: RevisionId,
    ) -> Result<ThemeRecord, StorageError> {
        check_stored(id)?;
        let at = self.timestamp();
        commit_revision(self.asset_write_parts()?, at, background, |scope| {
            require_current(scope.tx, id, expected)?;
            let current = record(scope.tx, id)?;
            let settings = scope.pictured(settings)?;
            if current.theme.settings() == &settings {
                return Ok(Err(Box::new(current)));
            }
            let mut theme = current.theme;
            theme.edit(settings, scope.revision).map_err(theme_error)?;
            Ok(Ok(Draft {
                theme,
                parent: Some(expected),
                kind: RevisionKind::Edit,
                restored_from: None,
            }))
        })
    }

    /// Saves a new name over `expected`.
    pub(crate) fn rename_theme(
        &mut self,
        id: ThemeId,
        name: String,
        expected: RevisionId,
    ) -> Result<ThemeRecord, StorageError> {
        check_stored(id)?;
        let at = self.timestamp();
        commit_revision(self.asset_write_parts()?, at, None, |scope| {
            require_current(scope.tx, id, expected)?;
            let current = record(scope.tx, id)?;
            let mut theme = current.theme.clone();
            theme.rename(&name, scope.revision).map_err(theme_error)?;
            if theme.name() == current.theme.name() {
                return Ok(Err(Box::new(current)));
            }
            Ok(Ok(Draft {
                theme,
                parent: Some(expected),
                kind: RevisionKind::Edit,
                restored_from: None,
            }))
        })
    }

    /// Saves an earlier revision's name and settings as a new revision over
    /// `expected`. The current content is not read, so this also recovers a
    /// Theme whose latest revision is damaged.
    pub(crate) fn restore_theme_revision(
        &mut self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> Result<ThemeRecord, StorageError> {
        let at = self.timestamp();
        commit_revision(self.asset_write_parts()?, at, None, |scope| {
            let source = load(scope.tx, revision)?.theme;
            let id = source.id();
            require_current(scope.tx, id, expected)?;
            // Archiving moves no head, so History may be older than the archive.
            if theme_row(scope.tx, id)?.archived_at.is_some() {
                return Err(StorageError::Archived {
                    kind: RecordKind::Theme,
                });
            }
            let theme = Theme::new(id, source.name(), source.settings().clone(), scope.revision)
                .map_err(theme_error)?;
            Ok(Ok(Draft {
                theme,
                parent: Some(expected),
                kind: RevisionKind::Restoration,
                restored_from: Some(revision),
            }))
        })
    }

    /// Makes one Theme, or Ordo Black, the parish default.
    pub(crate) fn set_default_theme(&mut self, id: Option<ThemeId>) -> Result<(), StorageError> {
        let id = id.filter(|id| *id != ordo_black().id());
        let (conn, _ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        if let Some(id) = id {
            // A damaged or archived Theme cannot become the default.
            if record(&tx, id)?.archived_at.is_some() {
                return Err(StorageError::Archived {
                    kind: RecordKind::Theme,
                });
            }
        }
        write(
            &tx,
            &mut steps,
            "UPDATE theme SET is_parish_default = 0 WHERE is_parish_default = 1",
            [],
        )?;
        if let Some(id) = id
            && write(
                &tx,
                &mut steps,
                "UPDATE theme SET is_parish_default = 1 WHERE id = ?1",
                params![id.to_string()],
            )? == 0
        {
            return Err(not_found(id));
        }
        tx.commit().map_err(map_error)
    }

    /// Archives one Theme that is not the parish default.
    pub(crate) fn archive_theme(&mut self, id: ThemeId) -> Result<(), StorageError> {
        let stamp = timestamp_text(self.timestamp())?;
        let (conn, _ids, fault) = self.write_parts()?;
        change_archive(conn, fault, id, Some(stamp))
    }

    /// Brings one archived Theme back.
    pub(crate) fn unarchive_theme(&mut self, id: ThemeId) -> Result<(), StorageError> {
        let (conn, _ids, fault) = self.write_parts()?;
        change_archive(conn, fault, id, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn a_failed_commit_succeeds_only_when_both_rows_landed() {
        let dir = TempDir::new("failed-commit");
        let mut conn = Connection::open(dir.path().join("p.sqlite3")).expect("open");
        crate::migrations::open_and_migrate(&mut conn, &crate::migrations::bundled())
            .expect("migrate");
        let layout = AssetLayout::new(&dir.path().join("assets"));
        std::fs::create_dir_all(dir.path().join("assets")).expect("assets");
        let asset = EntityId::from_random_bytes([1; 16]);
        let revision = RevisionId::from_entity(EntityId::from_random_bytes([2; 16]));
        let theme = EntityId::from_random_bytes([3; 16]);
        let failed = || StorageError::Sqlite("disk I/O error".to_owned());
        let plant = || std::fs::write(layout.path(asset), b"abc").expect("file");
        let settle =
            |conn: &Connection| after_failed_commit(conn, &layout, asset, revision, failed());

        // Nothing landed: the file goes and the error stands.
        plant();
        assert_eq!(settle(&conn), Err(failed()));
        assert!(!layout.path(asset).exists());

        // The asset row alone does not confirm the Theme: keep the file.
        plant();
        conn.execute(
            "INSERT INTO managed_asset (id, sha256, byte_len, media_type, created_at) \
             VALUES (?1, ?2, 3, 'image/png', '2023-11-14T22:13:20.000Z')",
            params![asset.to_string(), "a".repeat(64)],
        )
        .expect("asset row");
        assert_eq!(settle(&conn), Err(failed()));
        assert!(layout.path(asset).exists());

        // Both landed: the Theme exists, so this is a success.
        conn.execute(
            "INSERT INTO theme (id, created_at) VALUES (?1, '2023-11-14T22:13:20.000Z')",
            params![theme.to_string()],
        )
        .expect("theme row");
        conn.execute(
            "INSERT INTO theme_revision (id, theme_id, kind, content, content_sha256, \
             background_asset_id, created_at) \
             VALUES (?1, ?2, 'creation', '{}', ?3, ?4, '2023-11-14T22:13:20.000Z')",
            params![
                revision.to_string(),
                theme.to_string(),
                "a".repeat(64),
                asset.to_string()
            ],
        )
        .expect("revision row");
        assert_eq!(settle(&conn), Ok(()));
        assert!(layout.path(asset).exists());

        // The check itself fails: keep the file and the error.
        for drop in [
            "DROP TABLE theme_revision",
            "DROP TABLE theme",
            "DROP TABLE managed_asset",
        ] {
            conn.execute(drop, []).expect("break the check");
        }
        assert_eq!(settle(&conn), Err(failed()));
        assert!(layout.path(asset).exists());
    }
}
