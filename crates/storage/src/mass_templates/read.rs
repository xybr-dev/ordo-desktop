//! Reading Mass templates: the current state, history and used identities.
//!
//! Every read re-hashes and strictly decodes the revision; anything that does
//! not check out is `RevisionIntegrity`, never repaired.

use std::collections::{BTreeMap, BTreeSet};

use domain::identity::{MassTemplateId, RevisionId, Timestamp};
use domain::mass_planning::{
    HydrateReserved, HydrateTemplate, MassTemplate, MassTemplateDraft, MassTemplateError,
    MassTemplates,
};
use domain::revisions::RevisionKind;
use rusqlite::{OptionalExtension, Transaction, params};

use super::{
    DamagedMassTemplate, MassTemplateContent, MassTemplateHistoryEntry, MassTemplateList,
    MassTemplateRecord, MassTemplateRevision, content,
};
use crate::chain::{self, read_error};
use crate::worker::Core;
use crate::{RecordKind, StorageError, assets, map_error};

/// The columns of one template row.
pub(super) struct TemplateRow {
    pub(super) language: String,
    pub(super) is_fallback: bool,
    pub(super) created_at: Timestamp,
    pub(super) archived_at: Option<Timestamp>,
}

fn not_found(id: MassTemplateId) -> StorageError {
    StorageError::NotFound {
        kind: RecordKind::MassTemplate,
        id: id.entity(),
    }
}

pub(super) fn template_row(
    tx: &Transaction<'_>,
    id: MassTemplateId,
) -> Result<TemplateRow, StorageError> {
    // An unreadable row is reported against the latest revision.
    let damaged = || match head(tx, id) {
        Ok(id) => StorageError::RevisionIntegrity { id },
        Err(error) => error,
    };
    let row = tx
        .query_row(
            "SELECT language, is_fallback, created_at, archived_at FROM mass_template \
             WHERE id = ?1",
            params![id.to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()
        .map_err(|error| read_error(error, damaged()))?;
    let (language, is_fallback, created_at, archived_at) = row.ok_or_else(|| not_found(id))?;
    let time = |text: &str| Timestamp::parse(text).map_err(|_| damaged());
    Ok(TemplateRow {
        language,
        is_fallback,
        created_at: time(&created_at)?,
        archived_at: archived_at.as_deref().map(time).transpose()?,
    })
}

/// The revision with no child. A template whose chain has no single head is
/// damaged.
pub(super) fn head(tx: &Transaction<'_>, id: MassTemplateId) -> Result<RevisionId, StorageError> {
    chain::head(
        tx,
        "SELECT id FROM mass_template_revision WHERE template_id = ?1 AND NOT EXISTS \
         (SELECT 1 FROM mass_template_revision child \
         WHERE child.parent_id = mass_template_revision.id) ORDER BY id LIMIT 2",
        id.entity(),
    )
}

/// The one-template library's view of a stored state, so that reads and writes
/// apply the domain's own rules.
pub(super) fn checked(stored: HydrateTemplate) -> Result<MassTemplate, MassTemplateError> {
    let id = stored.id;
    let library = MassTemplates::hydrate(vec![stored], Vec::new()).map_err(|error| error.cause)?;
    library.template(id).cloned()
}

/// One verified revision and the template it belongs to.
pub(super) struct Loaded {
    pub(super) template: MassTemplateId,
    pub(super) language: String,
    pub(super) revision: MassTemplateRevision,
}

/// Reads, verifies and decodes one revision.
pub(super) fn load(tx: &Transaction<'_>, id: RevisionId) -> Result<Loaded, StorageError> {
    let damaged = || StorageError::RevisionIntegrity { id };
    let row = tx
        .query_row(
            "SELECT r.template_id, r.parent_id, r.kind, r.session_id, r.restored_from_id, \
             r.content, r.content_sha256, r.created_at, t.language \
             FROM mass_template_revision r JOIN mass_template t ON t.id = r.template_id \
             WHERE r.id = ?1",
            params![id.to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                ))
            },
        )
        .optional()
        .map_err(|error| read_error(error, damaged()))?;
    let Some((template, parent, kind, session, restored_from, text, sha256, created_at, language)) =
        row
    else {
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
    let content = content::decode(&text).ok_or_else(damaged)?;
    let template: MassTemplateId = template.parse().map_err(|_| damaged())?;
    let built =
        checked(stored_state(template, &language, id, content.clone())).map_err(|_| damaged())?;
    // Only the display name of a language is canonical.
    if built.language() != language {
        return Err(damaged());
    }
    Ok(Loaded {
        template,
        language,
        revision: MassTemplateRevision {
            content,
            parent: revision(parent)?,
            kind: RevisionKind::parse(&kind).ok_or_else(damaged)?,
            session: session
                .map(|session| session.parse().map_err(|_| damaged()))
                .transpose()?,
            restored_from: revision(restored_from)?,
            created_at: Timestamp::parse(&created_at).map_err(|_| damaged())?,
        },
    })
}

/// An active, non-fallback template holding `content`.
pub(super) fn stored_state(
    id: MassTemplateId,
    language: &str,
    revision: RevisionId,
    content: MassTemplateContent,
) -> HydrateTemplate {
    let mut draft = MassTemplateDraft::new(content.name, language, content.sections);
    draft.details = content.details;
    HydrateTemplate {
        id,
        draft,
        revision,
        fallback: false,
        archived: false,
    }
}

/// One template in its current state.
pub(super) fn record(
    tx: &Transaction<'_>,
    id: MassTemplateId,
) -> Result<MassTemplateRecord, StorageError> {
    let row = template_row(tx, id)?;
    let revision = head(tx, id)?;
    let loaded = load(tx, revision)?.revision;
    let mut stored = stored_state(id, &row.language, revision, loaded.content);
    stored.fallback = row.is_fallback;
    stored.archived = row.archived_at.is_some();
    let template = checked(stored).map_err(|_| StorageError::RevisionIntegrity { id: revision })?;
    Ok(MassTemplateRecord {
        template,
        created_at: row.created_at,
        archived_at: row.archived_at,
        edited_at: loaded.created_at,
    })
}

/// The time of the current revision, for a template that cannot be read.
fn current_time(tx: &Transaction<'_>, id: MassTemplateId) -> Option<Timestamp> {
    let text = tx
        .query_row(
            "SELECT created_at FROM mass_template_revision WHERE id = ?1",
            params![head(tx, id).ok()?.to_string()],
            |row| row.get::<_, String>(0),
        )
        .ok()?;
    Timestamp::parse(&text).ok()
}

impl Core {
    /// Reads every template; a damaged one is listed apart and hides no other.
    pub(crate) fn mass_templates(&mut self) -> Result<MassTemplateList, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        let mut statement = tx
            // Comparing keeps the flags readable whatever the columns hold.
            .prepare(
                "SELECT id, is_fallback IS 1, archived_at IS NOT NULL FROM mass_template \
                 ORDER BY created_at, id",
            )
            .map_err(map_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            })
            .map_err(map_error)?;
        let mut list = MassTemplateList {
            templates: Vec::new(),
            damaged: Vec::new(),
        };
        for row in rows {
            let (id, is_fallback, is_archived) = row.map_err(map_error)?;
            let id: MassTemplateId = id
                .parse()
                .map_err(|_| StorageError::Sqlite("corrupt Mass template id".to_owned()))?;
            match record(&tx, id) {
                Ok(template) => list.templates.push(template),
                Err(error @ StorageError::RevisionIntegrity { .. }) => {
                    list.damaged.push(DamagedMassTemplate {
                        id,
                        error,
                        is_fallback,
                        is_archived,
                        edited_at: current_time(&tx, id),
                    });
                }
                Err(error) => return Err(error),
            }
        }
        Ok(list)
    }

    /// Reads one template or reports `NotFound`.
    pub(crate) fn mass_template(
        &mut self,
        id: MassTemplateId,
    ) -> Result<MassTemplateRecord, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        record(&tx, id)
    }

    /// The identities in every readable revision, by template.
    pub(crate) fn mass_template_identities(
        &mut self,
    ) -> Result<Vec<HydrateReserved>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        let mut statement = tx
            .prepare("SELECT template_id, content FROM mass_template_revision")
            .map_err(map_error)?;
        let mut rows = statement.query([]).map_err(map_error)?;
        let mut used = BTreeMap::new();
        while let Some(row) = rows.next().map_err(map_error)? {
            // An unreadable revision cannot be restored, so it reserves nothing.
            let (Ok(id), Ok(text)) = (row.get::<_, String>(0), row.get::<_, String>(1)) else {
                continue;
            };
            let (Ok(id), Some(content)) = (id.parse::<MassTemplateId>(), content::decode(&text))
            else {
                continue;
            };
            let (sections, items): &mut (BTreeSet<_>, BTreeSet<_>) = used.entry(id).or_default();
            for section in content.sections.sections() {
                sections.insert(section.id());
                items.extend(section.items().iter().map(|item| item.id()));
            }
        }
        Ok(used
            .into_iter()
            .map(|(template, (sections, items))| HydrateReserved {
                template,
                sections: sections.into_iter().collect(),
                items: items.into_iter().collect(),
            })
            .collect())
    }

    /// One template's revisions, oldest first; a damaged one keeps its place.
    pub(crate) fn mass_template_history(
        &mut self,
        id: MassTemplateId,
    ) -> Result<Vec<MassTemplateHistoryEntry>, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        template_row(&tx, id)?;
        let links = chain::chain(
            &tx,
            "SELECT id, parent_id, created_at FROM mass_template_revision \
             WHERE template_id = ?1 ORDER BY id",
            id.entity(),
        )?;
        let mut history = Vec::with_capacity(links.len());
        for link in links {
            let revision = match load(&tx, link.id) {
                Ok(loaded) => Ok(loaded.revision),
                Err(error @ StorageError::RevisionIntegrity { .. }) => Err(error),
                Err(error) => return Err(error),
            };
            history.push(MassTemplateHistoryEntry {
                id: link.id,
                created_at: link.created_at,
                revision,
            });
        }
        Ok(history)
    }
}
