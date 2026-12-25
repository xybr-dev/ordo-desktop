//! Storing a new picture in the transaction that writes the revision naming
//! it, so that neither is ever kept without the other.

use domain::identity::{EntityId, ManagedAssetId, RevisionId, Timestamp};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::AssetLayout;
use crate::parish_store::write::{MAX_ID_ATTEMPTS, WriteSteps, write};
use crate::parish_store::{AssetUpload, ManagedAssetRecord};
use crate::worker::Sources;
use crate::{ContentHash, RecordKind, StorageError, map_error};

/// A new picture, checked and hashed before any transaction opens.
pub(crate) struct Picture {
    upload: AssetUpload,
    sha256: ContentHash,
    byte_len: i64,
}

impl Picture {
    /// Refuses a picture before any statement runs or any byte is hashed.
    /// `field` names the picture in a refusal of its bytes.
    pub(crate) fn check(upload: AssetUpload, field: &'static str) -> Result<Self, StorageError> {
        let refused = |field, reason| StorageError::InvalidInput { field, reason };
        if !matches!(upload.media_type.as_str(), "image/png" | "image/jpeg") {
            return Err(refused("media_type", "unsupported"));
        }
        if upload.bytes.is_empty() {
            return Err(refused(field, "empty"));
        }
        let byte_len =
            i64::try_from(upload.bytes.len()).map_err(|_| refused(field, "too large"))?;
        let sha256 = super::hash(&upload.bytes);
        Ok(Self {
            upload,
            sha256,
            byte_len,
        })
    }

    /// Writes the file under `id`, then its row. When this or anything after it
    /// fails before the commit, the caller removes the file.
    #[allow(clippy::too_many_arguments)] // The parts of one write.
    pub(crate) fn store(
        self,
        tx: &Transaction<'_>,
        steps: &mut WriteSteps,
        layout: &AssetLayout,
        asset_fault: &mut bool,
        id: ManagedAssetId,
        at: Timestamp,
        created: &str,
    ) -> Result<(), StorageError> {
        let fail_midway = std::mem::take(asset_fault);
        super::write_file(layout, id.entity(), &self.upload.bytes, fail_midway)?;
        let asset = ManagedAssetRecord {
            id,
            sha256: self.sha256,
            byte_len: self.byte_len.unsigned_abs(),
            media_type: self.upload.media_type,
            created_at: at,
        };
        write(
            tx,
            steps,
            "INSERT INTO managed_asset (id, sha256, byte_len, media_type, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                asset.id.to_string(),
                asset.sha256.to_string(),
                self.byte_len,
                asset.media_type,
                created
            ],
        )?;
        Ok(())
    }
}

/// Whether the asset has a row. The row's values are checked by its reader.
pub(crate) fn has_asset(tx: &Transaction<'_>, id: ManagedAssetId) -> Result<bool, StorageError> {
    Ok(tx
        .query_row(
            "SELECT 1 FROM managed_asset WHERE id = ?1",
            params![id.to_string()],
            |_row| Ok(()),
        )
        .optional()
        .map_err(map_error)?
        .is_some())
}

/// Draws an asset identity whose row and file are both absent.
pub(crate) fn draw_asset_id(
    tx: &Transaction<'_>,
    ids: &mut Sources,
    layout: &AssetLayout,
) -> Result<ManagedAssetId, StorageError> {
    for _ in 0..MAX_ID_ATTEMPTS {
        let id = EntityId::from_random_bytes(ids.next_bytes());
        let asset = ManagedAssetId::from_entity(id);
        if !has_asset(tx, asset)? && !super::file_exists(layout, id)? {
            return Ok(asset);
        }
    }
    Err(StorageError::IdentityExhausted {
        kind: RecordKind::ManagedAsset,
    })
}

/// Settles a commit that reported `error`, which can still mean it landed.
/// `Ok` when the asset row is there and `named_by`, a query of the revision
/// `?1` and the asset `?2`, finds the row that names it, so the caller has its
/// write and a retry does not make a second one. Keeps the file when its row is
/// there, or when that cannot be checked: an unreferenced file is quarantined on
/// the next open, a referenced missing file is a loss.
pub(crate) fn after_failed_commit(
    conn: &Connection,
    layout: &AssetLayout,
    asset_id: EntityId,
    revision: RevisionId,
    named_by: &'static str,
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
        super::remove_files(layout, asset_id);
        return Err(error);
    }
    let row = conn
        .query_row(
            named_by,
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
