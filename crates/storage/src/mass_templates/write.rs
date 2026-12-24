//! Writing Mass templates: create, save, restore, the fallback and archive.
//!
//! All SQL is a literal with parameters, run through the shared
//! fault-injecting `write` helper.

use domain::identity::{ArrangementId, HistorySessionId, MassTemplateId, RevisionId, Timestamp};
use domain::mass_planning::{MassTemplateDraft, MassTemplateError, TemplateItem, TemplateItemKind};
use domain::mass_sections::{MassSections, SectionError};
use domain::revisions::RevisionKind;
use domain::song_library::match_key;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use super::read::{checked, head, load, record, stored_state, template_row};
use super::{MassTemplateContent, MassTemplateRecord, content};
use crate::parish_store::write::{WriteSteps, insert_entity, timestamp_text, write};
use crate::worker::{Core, Sources};
use crate::{RecordKind, StorageError, assets, map_error};

/// How a new revision links to its template's chain.
struct Link {
    template: MassTemplateId,
    parent: Option<RevisionId>,
    kind: RevisionKind,
    session: Option<HistorySessionId>,
    restored_from: Option<RevisionId>,
}

fn refused(error: MassTemplateError) -> StorageError {
    StorageError::MassTemplateRefused(error)
}

fn archived() -> StorageError {
    StorageError::Archived {
        kind: RecordKind::MassTemplate,
    }
}

/// Checks `content` against the template's own rules and the other templates,
/// and returns the language's display name. `own` is `None` for a new template.
/// Identities and links in `previous` are already this template's.
fn check_rules(
    tx: &Transaction<'_>,
    own: Option<MassTemplateId>,
    language: &str,
    content: &MassTemplateContent,
    previous: Option<&MassSections<TemplateItem>>,
) -> Result<&'static str, StorageError> {
    // Any identity and revision will do: the rules checked do not read them.
    let any = domain::identity::EntityId::from_random_bytes([0; 16]);
    let built = checked(stored_state(
        own.unwrap_or(MassTemplateId::from_entity(any)),
        language,
        RevisionId::from_entity(any),
        content.clone(),
    ))
    .map_err(refused)?;
    let own = own.map(|id| id.to_string());
    check_name(tx, own.as_deref(), &content.name)?;
    check_identities(tx, own.as_deref(), &content.sections, previous)?;
    check_links(tx, &content.sections, previous)?;
    Ok(built.language())
}

/// An identity new to this template must not be in any revision of another one.
fn check_identities(
    tx: &Transaction<'_>,
    own: Option<&str>,
    sections: &MassSections<TemplateItem>,
    previous: Option<&MassSections<TemplateItem>>,
) -> Result<(), StorageError> {
    // Canonical content spells each identity as `"id":"…"`.
    let pair = |id: String| ["\"id\":\"", &id, "\""].concat();
    let mut new = Vec::new();
    for section in sections.sections() {
        let id = section.id();
        if previous.is_none_or(|previous| previous.section(id).is_none()) {
            let error = SectionError::DuplicateSection(id);
            new.push((pair(id.to_string()), error));
        }
        for item in section.items() {
            let id = item.id();
            if previous.is_none_or(|previous| previous.item(id).is_none()) {
                let error = SectionError::DuplicateItem(id);
                new.push((pair(id.to_string()), error));
            }
        }
    }
    if new.is_empty() {
        return Ok(());
    }
    let mut statement = tx
        .prepare("SELECT content FROM mass_template_revision WHERE template_id IS NOT ?1")
        .map_err(map_error)?;
    let mut rows = statement.query(params![own]).map_err(map_error)?;
    let mut taken = vec![false; new.len()];
    while let Some(row) = rows.next().map_err(map_error)? {
        // Damaged text still reserves the identities it spells.
        let Ok(bytes) = row.get_ref(0).map_err(map_error)?.as_bytes() else {
            continue;
        };
        let text = String::from_utf8_lossy(bytes);
        for (taken, (pair, _)) in taken.iter_mut().zip(&new) {
            *taken = *taken || text.contains(pair.as_str());
        }
    }
    match new.into_iter().zip(taken).find(|(_, taken)| *taken) {
        Some(((_, error), _)) => Err(refused(MassTemplateError::Section(error))),
        None => Ok(()),
    }
}

/// A link that `previous` does not already hold needs its Arrangement stored.
fn check_links(
    tx: &Transaction<'_>,
    sections: &MassSections<TemplateItem>,
    previous: Option<&MassSections<TemplateItem>>,
) -> Result<(), StorageError> {
    fn links(sections: &MassSections<TemplateItem>) -> impl Iterator<Item = ArrangementId> {
        let items = sections
            .sections()
            .iter()
            .flat_map(|section| section.items());
        items.filter_map(|item| match item.kind() {
            TemplateItemKind::Song { arrangement } => Some(*arrangement),
            _ => None,
        })
    }
    for arrangement in links(sections) {
        if previous.is_some_and(|previous| links(previous).any(|held| held == arrangement)) {
            continue;
        }
        let found = tx
            .query_row(
                "SELECT 1 FROM arrangement WHERE id = ?1",
                params![arrangement.to_string()],
                |_row| Ok(()),
            )
            .optional()
            .map_err(map_error)?
            .is_some();
        if !found {
            return Err(StorageError::MissingReference {
                kind: RecordKind::Arrangement,
                id: arrangement.entity(),
            });
        }
    }
    Ok(())
}

/// Names are unique among current states. A damaged one has no readable name.
fn check_name(tx: &Transaction<'_>, own: Option<&str>, name: &str) -> Result<(), StorageError> {
    let key = match_key(name);
    let mut statement = tx
        .prepare(
            "SELECT content FROM mass_template_revision WHERE template_id IS NOT ?1 \
             AND NOT EXISTS (SELECT 1 FROM mass_template_revision child \
             WHERE child.parent_id = mass_template_revision.id)",
        )
        .map_err(map_error)?;
    let mut rows = statement.query(params![own]).map_err(map_error)?;
    while let Some(row) = rows.next().map_err(map_error)? {
        let other = row
            .get::<_, String>(0)
            .ok()
            .and_then(|text| content::decode(&text));
        if other.is_some_and(|other| match_key(&other.name) == key) {
            return Err(refused(MassTemplateError::DuplicateName));
        }
    }
    Ok(())
}

fn insert_revision(
    tx: &Transaction<'_>,
    ids: &mut Sources,
    steps: &mut WriteSteps,
    link: &Link,
    content: &MassTemplateContent,
    at: Timestamp,
) -> Result<(), StorageError> {
    let created = timestamp_text(at)?;
    let text = content::encode(content).ok_or(StorageError::InvalidInput {
        field: "template",
        reason: "cannot be written",
    })?;
    let sha256 = assets::hash(text.as_bytes()).to_string();
    insert_entity(ids, steps, RecordKind::Revision, |id, steps| {
        write(
            tx,
            steps,
            "INSERT INTO mass_template_revision (id, template_id, parent_id, kind, session_id, \
             restored_from_id, content, content_sha256, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id.to_string(),
                link.template.to_string(),
                link.parent.map(|parent| parent.to_string()),
                link.kind.as_str(),
                link.session.map(|session| session.to_string()),
                link.restored_from.map(|from| from.to_string()),
                text,
                sha256,
                created
            ],
        )
    })?;
    Ok(())
}

/// Refuses a write whose base is not the template's latest revision, or any
/// write of content to an archived one.
fn require_editable(
    tx: &Transaction<'_>,
    id: MassTemplateId,
    expected: RevisionId,
) -> Result<(), StorageError> {
    let row = template_row(tx, id)?;
    let latest = head(tx, id)?;
    if latest != expected {
        return Err(StorageError::StaleRevision {
            entity_latest: latest,
        });
    }
    // Archiving moves no head, so a base may be older than the archive.
    if row.archived_at.is_some() {
        return Err(archived());
    }
    Ok(())
}

impl Core {
    /// Creates a template with its creation revision.
    pub(crate) fn create_mass_template(
        &mut self,
        draft: MassTemplateDraft,
    ) -> Result<MassTemplateRecord, StorageError> {
        let at = self.timestamp();
        let created = timestamp_text(at)?;
        let content = MassTemplateContent {
            name: draft.name,
            details: draft.details,
            sections: draft.sections,
        };
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let language = check_rules(&tx, None, &draft.language, &content, None)?;
        let id = insert_entity(ids, &mut steps, RecordKind::MassTemplate, |id, steps| {
            write(
                &tx,
                steps,
                "INSERT INTO mass_template (id, language, is_fallback, created_at) \
                 VALUES (?1, ?2, NOT EXISTS (SELECT 1 FROM mass_template WHERE language = ?2), ?3)",
                params![id.to_string(), language, created],
            )
        })?;
        let link = Link {
            template: MassTemplateId::from_entity(id),
            parent: None,
            kind: RevisionKind::Creation,
            session: None,
            restored_from: None,
        };
        insert_revision(&tx, ids, &mut steps, &link, &content, at)?;
        let stored = record(&tx, link.template)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }

    /// Saves new content over `expected`.
    pub(crate) fn save_mass_template(
        &mut self,
        id: MassTemplateId,
        content: MassTemplateContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> Result<MassTemplateRecord, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        require_editable(&tx, id, expected)?;
        let current = record(&tx, id)?;
        let before = MassTemplateContent::from(&current.template);
        if before == content {
            return Ok(current);
        }
        let language = current.template.language();
        check_rules(&tx, Some(id), language, &content, Some(&before.sections))?;
        let link = Link {
            template: id,
            parent: Some(expected),
            kind: RevisionKind::Edit,
            session: Some(session),
            restored_from: None,
        };
        insert_revision(&tx, ids, &mut steps, &link, &content, at)?;
        let stored = record(&tx, id)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }

    /// Saves an earlier revision's content as a new revision over `expected`.
    /// The current content need not be readable, so this also recovers a
    /// template whose latest revision is damaged.
    pub(crate) fn restore_mass_template_revision(
        &mut self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> Result<MassTemplateRecord, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let source = load(&tx, revision)?;
        let id = source.template;
        require_editable(&tx, id, expected)?;
        let before = match load(&tx, expected) {
            Ok(current) => Some(current.revision.content.sections),
            Err(StorageError::RevisionIntegrity { .. }) => None,
            Err(error) => return Err(error),
        };
        let content = source.revision.content;
        check_rules(&tx, Some(id), &source.language, &content, before.as_ref())?;
        let link = Link {
            template: id,
            parent: Some(expected),
            kind: RevisionKind::Restoration,
            session: None,
            restored_from: Some(revision),
        };
        insert_revision(&tx, ids, &mut steps, &link, &content, at)?;
        let stored = record(&tx, id)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }

    /// Moves the fallback role of one language to `id`.
    pub(crate) fn choose_fallback_mass_template(
        &mut self,
        id: MassTemplateId,
    ) -> Result<Option<MassTemplateId>, StorageError> {
        let (conn, _ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        // A damaged or archived template cannot take the role.
        let chosen = record(&tx, id)?;
        if chosen.archived_at.is_some() {
            return Err(archived());
        }
        if chosen.template.is_fallback() {
            return Ok(None);
        }
        let language = chosen.template.language();
        let previous = tx
            .query_row(
                "SELECT id FROM mass_template WHERE language = ?1 AND is_fallback = 1",
                params![language],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(map_error)?
            .map(|previous| {
                previous
                    .parse()
                    .map_err(|_| StorageError::Sqlite("corrupt Mass template id".to_owned()))
            })
            .transpose()?;
        write(
            &tx,
            &mut steps,
            "UPDATE mass_template SET is_fallback = 0 WHERE language = ?1 AND is_fallback = 1",
            params![language],
        )?;
        write(
            &tx,
            &mut steps,
            "UPDATE mass_template SET is_fallback = 1 WHERE id = ?1",
            params![id.to_string()],
        )?;
        tx.commit().map_err(map_error)?;
        Ok(previous)
    }

    /// Archives one template and takes its fallback role.
    pub(crate) fn archive_mass_template(&mut self, id: MassTemplateId) -> Result<(), StorageError> {
        let stamp = timestamp_text(self.timestamp())?;
        self.change_mass_template_archive(id, Some(stamp))
    }

    /// Brings one archived template back.
    pub(crate) fn unarchive_mass_template(
        &mut self,
        id: MassTemplateId,
    ) -> Result<(), StorageError> {
        self.change_mass_template_archive(id, None)
    }

    /// Sets or clears `archived_at`. The content is not read, so a damaged
    /// template can still be put away.
    fn change_mass_template_archive(
        &mut self,
        id: MassTemplateId,
        at: Option<String>,
    ) -> Result<(), StorageError> {
        let (conn, _ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let row = template_row(&tx, id)?;
        let kind = RecordKind::MassTemplate;
        match &at {
            Some(_) if row.archived_at.is_some() => {
                return Err(StorageError::AlreadyArchived { kind });
            }
            None if row.archived_at.is_none() => return Err(StorageError::NotArchived { kind }),
            _ => {}
        }
        write(
            &tx,
            &mut steps,
            "UPDATE mass_template SET archived_at = ?2, \
             is_fallback = is_fallback AND ?2 IS NULL WHERE id = ?1",
            params![id.to_string(), at],
        )?;
        tx.commit().map_err(map_error)
    }
}
