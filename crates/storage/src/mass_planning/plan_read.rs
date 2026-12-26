//! Reading Mass plans: the current state, history, used identities and uses.
//!
//! Every read re-hashes and strictly decodes the revision; anything that does
//! not check out is `RevisionIntegrity`, never repaired.

use domain::identity::{CelebrationId, MassPlanId, MassTemplateId, RevisionId, ThemeId, Timestamp};
use domain::mass_planning::{TitleAppearance, TitleCue};
use domain::song_library::ArchiveState;
use domain::themes::Background;
use rusqlite::{OptionalExtension, Transaction, params};

use super::rows::{self, Table};
use super::{
    DamagedMassPlan, MassPlanContent, MassPlanHistoryEntry, MassPlanList, MassPlanRecord,
    PlanningRevision, celebrations, liturgy_copy, plan_content as content, plan_identities,
};
use crate::chain::read_error;
use crate::worker::Core;
use crate::{RecordKind, StorageError, map_error};

pub(super) const TABLE: Table = Table {
    head: "SELECT id FROM mass_plan_revision WHERE plan_id = ?1 AND NOT EXISTS \
           (SELECT 1 FROM mass_plan_revision child \
           WHERE child.parent_id = mass_plan_revision.id) ORDER BY id LIMIT 2",
    chain: "SELECT id, parent_id, created_at FROM mass_plan_revision \
            WHERE plan_id = ?1 ORDER BY id",
    load: "SELECT plan_id, parent_id, kind, session_id, restored_from_id, content, \
           content_sha256, created_at, title_asset_id FROM mass_plan_revision WHERE id = ?1",
    insert: "INSERT INTO mass_plan_revision (id, plan_id, parent_id, kind, session_id, \
             restored_from_id, content, content_sha256, created_at, title_asset_id) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    values: 10,
};

/// The picture a title Cue names, kept on the revision's row.
pub(super) fn title_asset(cue: &TitleCue) -> Option<String> {
    match &cue.appearance {
        TitleAppearance::Background(Background::Image { asset, .. }) => Some(asset.to_string()),
        _ => None,
    }
}

/// The columns of one plan row.
pub(super) struct PlanRow {
    pub(super) celebration: CelebrationId,
    pub(super) created_at: Timestamp,
    /// Its own state, whatever its Celebration's is.
    pub(super) archive: ArchiveState,
}

pub(super) fn plan_row(tx: &Transaction<'_>, id: MassPlanId) -> Result<PlanRow, StorageError> {
    // An unreadable row is reported against the latest revision.
    let damaged = || match rows::head(tx, &TABLE, id.entity()) {
        Ok(id) => StorageError::RevisionIntegrity { id },
        Err(error) => error,
    };
    let row = tx
        .query_row(
            "SELECT celebration_id, created_at, archived_at FROM mass_plan WHERE id = ?1",
            params![id.to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|error| read_error(error, damaged()))?;
    let (celebration, created_at, archived) = row.ok_or_else(|| StorageError::NotFound {
        kind: RecordKind::MassPlan,
        id: id.entity(),
    })?;
    Ok(PlanRow {
        celebration: celebration.parse().map_err(|_| damaged())?,
        created_at: Timestamp::parse(&created_at).map_err(|_| damaged())?,
        archive: rows::archive_state(archived.as_deref()).ok_or_else(damaged)?,
    })
}

/// Reads, verifies and decodes one revision. The plan's Celebration need not
/// be readable.
pub(super) fn load(
    tx: &Transaction<'_>,
    id: RevisionId,
) -> Result<(MassPlanId, PlanningRevision<MassPlanContent>), StorageError> {
    let damaged = || StorageError::RevisionIntegrity { id };
    let row = rows::load(tx, &TABLE, id)?;
    let stored = content::decode(&row.text).ok_or_else(damaged)?;
    let plan = MassPlanId::from_entity(row.owner);
    if row.asset != title_asset(&stored.title_cue) {
        return Err(damaged());
    }
    let celebration = plan_row(tx, plan)?.celebration;
    let celebration = content::stand_in(celebration, id).ok_or_else(damaged)?;
    let active = ArchiveState::Active;
    let built =
        content::checked(plan, id, &celebration, stored.clone(), active).map_err(|_| damaged())?;
    // Only the display name of a language is canonical.
    if built.language() != stored.language {
        return Err(damaged());
    }
    Ok((plan, row.revision(stored)))
}

/// One plan in its current state. A plan whose Celebration is damaged reports
/// that damage; one whose Celebration is missing is itself damaged.
pub(super) fn record(tx: &Transaction<'_>, id: MassPlanId) -> Result<MassPlanRecord, StorageError> {
    let row = plan_row(tx, id)?;
    let revision = rows::head(tx, &TABLE, id.entity())?;
    let damaged = || StorageError::RevisionIntegrity { id: revision };
    let celebration = celebrations::record(tx, row.celebration)
        .map_err(|error| match error {
            StorageError::NotFound { .. } => damaged(),
            other => other,
        })?
        .celebration;
    let (_, stored) = load(tx, revision)?;
    if !plan_identities::owned(tx, id, &stored.content)? {
        return Err(damaged());
    }
    let plan = content::checked(id, revision, &celebration, stored.content, row.archive)
        .map_err(|_| damaged())?;
    Ok(MassPlanRecord {
        plan,
        created_at: row.created_at,
        edited_at: stored.created_at,
    })
}

/// How many plans have a current revision for which `sql` finds `id`.
fn count(tx: &Transaction<'_>, sql: &'static str, id: String) -> Result<usize, StorageError> {
    let found: i64 = tx
        .query_row(sql, params![id], |row| row.get(0))
        .map_err(map_error)?;
    usize::try_from(found).map_err(|_| StorageError::Sqlite("impossible plan count".to_owned()))
}

impl Core {
    pub(super) fn mass_plans(&mut self) -> Result<MassPlanList, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        list(&tx)
    }
}

/// Every plan, as `tx` sees them.
pub(super) fn list(tx: &Transaction<'_>) -> Result<MassPlanList, StorageError> {
    let mut statement = tx
        .prepare(
            "SELECT id, celebration_id, archived_at IS NOT NULL FROM mass_plan \
                 ORDER BY created_at, id",
        )
        .map_err(map_error)?;
    let mut rows = statement.query([]).map_err(map_error)?;
    let mut list = MassPlanList {
        plans: Vec::new(),
        damaged: Vec::new(),
        reserved: plan_identities::reserved(tx)?,
    };
    while let Some(row) = rows.next().map_err(map_error)? {
        let id: MassPlanId = row
            .get::<_, String>(0)
            .map_err(map_error)?
            .parse()
            .map_err(|_| StorageError::Sqlite("corrupt Mass plan id".to_owned()))?;
        let celebration = row
            .get::<_, String>(1)
            .ok()
            .and_then(|text| text.parse().ok());
        let archived = row.get(2).map_err(map_error)?;
        match record(tx, id) {
            Ok(plan) => list.plans.push(plan),
            Err(error @ StorageError::RevisionIntegrity { .. }) => {
                list.damaged.push(DamagedMassPlan {
                    id,
                    celebration,
                    archived,
                    error,
                    edited_at: rows::current_time(tx, &TABLE, id.entity()),
                });
            }
            Err(error) => return Err(error),
        }
    }
    Ok(list)
}

impl Core {
    pub(super) fn mass_plan(&mut self, id: MassPlanId) -> Result<MassPlanRecord, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        record(&tx, id)
    }

    pub(super) fn mass_plan_history(
        &mut self,
        id: MassPlanId,
    ) -> Result<Vec<MassPlanHistoryEntry>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        plan_row(&tx, id)?;
        let mut origins = liturgy_copy::origins(&tx, id)?;
        let history = rows::history(&tx, &TABLE, id.entity(), |revision| {
            load(&tx, revision).map(|(_, revision)| revision)
        })?;
        Ok(history
            .into_iter()
            .map(|entry| MassPlanHistoryEntry {
                id: entry.id,
                created_at: entry.created_at,
                revision: entry.revision,
                origin: origins.remove(&entry.id).transpose(),
            })
            .collect())
    }

    pub(super) fn mass_plans_using_theme(&mut self, id: ThemeId) -> Result<usize, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        count(
            &tx,
            "SELECT COUNT(DISTINCT plan_id) FROM mass_plan_revision r WHERE NOT EXISTS \
             (SELECT 1 FROM mass_plan_revision child WHERE child.parent_id = r.id) \
             AND instr(r.content, '\"theme\":\"' || ?1 || '\"') > 0",
            id.to_string(),
        )
    }

    pub(super) fn mass_plans_from_template(
        &mut self,
        id: MassTemplateId,
    ) -> Result<usize, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        count(
            &tx,
            "SELECT COUNT(DISTINCT plan_id) FROM mass_plan_revision r WHERE NOT EXISTS \
             (SELECT 1 FROM mass_plan_revision child WHERE child.parent_id = r.id) \
             AND instr(r.content, '\"source\":\"' || ?1 || '\"') > 0",
            id.to_string(),
        )
    }
}
