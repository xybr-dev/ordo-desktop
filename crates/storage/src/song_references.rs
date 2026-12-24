//! Durable references to Song Library records.
//!
//! A Song or Arrangement may be named by records outside the Library: Mass
//! templates, Mass plans, immutable Presentation snapshots and Celebration
//! packages. [`durable_references`] returns the templates and Mass plans that
//! name it and the test planted references held in the worker's memory. Later
//! tasks add the snapshot and package queries here; the deletion review and the
//! delete transaction already call this one lookup (Decision 2).

use domain::identity::{MassPlanId, MassTemplateId};
use domain::song_library::{DurableReference, RecordRef};
use rusqlite::{Transaction, params};

use crate::worker::Core;
use crate::{StorageError, map_error};

/// Test-planted references; empty in a normal build (only the
/// fault-injection hooks write it).
#[derive(Clone, Debug, Default)]
pub(crate) struct PlantedReferences(Vec<(RecordRef, DurableReference)>);

impl PlantedReferences {
    /// Adds one reference; an identical pair is kept once.
    #[cfg(feature = "fault-injection")]
    pub(crate) fn insert(&mut self, target: RecordRef, reference: DurableReference) {
        if !self.0.contains(&(target, reference.clone())) {
            self.0.push((target, reference));
        }
    }

    /// Removes one reference; a missing pair changes nothing.
    #[cfg(feature = "fault-injection")]
    pub(crate) fn remove(&mut self, target: RecordRef, reference: &DurableReference) {
        self.0
            .retain(|(stored_target, stored)| stored_target != &target || stored != reference);
    }

    /// The planted references that name `target`, sorted and deduplicated.
    fn references_for(&self, target: RecordRef) -> Vec<DurableReference> {
        let mut references: Vec<DurableReference> = self
            .0
            .iter()
            .filter(|(stored_target, _)| *stored_target == target)
            .map(|(_, reference)| reference.clone())
            .collect();
        references.sort();
        references.dedup();
        references
    }
}

/// Every durable record that names the target.
pub(crate) fn durable_references(
    tx: &Transaction<'_>,
    target: RecordRef,
    planted: &PlantedReferences,
) -> Result<Vec<DurableReference>, StorageError> {
    let mut references = planted.references_for(target);
    references.extend(template_links(tx, target)?);
    references.extend(plan_links(tx, target)?);
    references.sort();
    references.dedup();
    Ok(references)
}

/// The Mass plans whose current revision names the target: their Song
/// Arrangements and their Choir. The content spells both as templates do.
fn plan_links(
    tx: &Transaction<'_>,
    target: RecordRef,
) -> Result<Vec<DurableReference>, StorageError> {
    let (sql, id) = match target {
        RecordRef::Arrangement(id) => (
            "SELECT plan_id FROM mass_plan_revision r WHERE NOT EXISTS \
             (SELECT 1 FROM mass_plan_revision child WHERE child.parent_id = r.id) \
             AND instr(r.content, '\"arrangement\":\"' || ?1 || '\"') > 0",
            id.to_string(),
        ),
        RecordRef::Song(id) => (
            "SELECT plan_id FROM mass_plan_revision r WHERE NOT EXISTS \
             (SELECT 1 FROM mass_plan_revision child WHERE child.parent_id = r.id) \
             AND EXISTS (SELECT 1 FROM arrangement a WHERE a.song_id = ?1 \
             AND instr(r.content, '\"arrangement\":\"' || a.id || '\"') > 0)",
            id.to_string(),
        ),
        RecordRef::Choir(id) => (
            "SELECT plan_id FROM mass_plan_revision r WHERE NOT EXISTS \
             (SELECT 1 FROM mass_plan_revision child WHERE child.parent_id = r.id) \
             AND instr(r.content, '\"choir\":\"' || ?1 || '\"') > 0",
            id.to_string(),
        ),
    };
    let mut statement = tx.prepare(sql).map_err(map_error)?;
    let rows = statement
        .query_map(params![id], |row| row.get::<_, String>(0))
        .map_err(map_error)?;
    let mut references = Vec::new();
    for row in rows {
        let plan: MassPlanId = row
            .map_err(map_error)?
            .parse()
            .map_err(|_| StorageError::Sqlite("corrupt Mass plan id".to_owned()))?;
        references.push(DurableReference::Other {
            kind: "Mass plan",
            id: plan.entity(),
        });
    }
    Ok(references)
}

/// The Mass templates whose current revision links the target, archived ones
/// included. Canonical content spells a link as `"arrangement":"…"`, which also
/// finds it in a revision that no longer decodes.
fn template_links(
    tx: &Transaction<'_>,
    target: RecordRef,
) -> Result<Vec<DurableReference>, StorageError> {
    let (sql, id) = match target {
        RecordRef::Arrangement(id) => (
            "SELECT template_id FROM mass_template_revision r WHERE NOT EXISTS \
             (SELECT 1 FROM mass_template_revision child WHERE child.parent_id = r.id) \
             AND instr(r.content, '\"arrangement\":\"' || ?1 || '\"') > 0",
            id.to_string(),
        ),
        RecordRef::Song(id) => (
            "SELECT template_id FROM mass_template_revision r WHERE NOT EXISTS \
             (SELECT 1 FROM mass_template_revision child WHERE child.parent_id = r.id) \
             AND EXISTS (SELECT 1 FROM arrangement a WHERE a.song_id = ?1 \
             AND instr(r.content, '\"arrangement\":\"' || a.id || '\"') > 0)",
            id.to_string(),
        ),
        RecordRef::Choir(_) => return Ok(Vec::new()),
    };
    let mut statement = tx.prepare(sql).map_err(map_error)?;
    let rows = statement
        .query_map(params![id], |row| row.get::<_, String>(0))
        .map_err(map_error)?;
    let mut references = Vec::new();
    for row in rows {
        let template: MassTemplateId = row
            .map_err(map_error)?
            .parse()
            .map_err(|_| StorageError::Sqlite("corrupt Mass template id".to_owned()))?;
        references.push(DurableReference::Other {
            kind: "Mass template",
            id: template.entity(),
        });
    }
    Ok(references)
}

impl Core {
    /// Plants one durable reference for a test.
    #[cfg(feature = "fault-injection")]
    pub(crate) fn plant_reference(
        &mut self,
        target: RecordRef,
        reference: DurableReference,
    ) -> Result<(), StorageError> {
        require_reference_target(target)?;
        self.planted_mut().insert(target, reference);
        Ok(())
    }

    /// Removes one planted durable reference.
    #[cfg(feature = "fault-injection")]
    pub(crate) fn remove_reference(
        &mut self,
        target: RecordRef,
        reference: DurableReference,
    ) -> Result<(), StorageError> {
        require_reference_target(target)?;
        self.planted_mut().remove(target, &reference);
        Ok(())
    }
}

/// Only a Song or Arrangement can be named by a durable reference.
#[cfg(feature = "fault-injection")]
fn require_reference_target(target: RecordRef) -> Result<(), StorageError> {
    if matches!(target, RecordRef::Choir(_)) {
        return Err(StorageError::InvalidInput {
            field: "target",
            reason: "a Choir cannot be referenced",
        });
    }
    Ok(())
}

// No public operation asks for a Choir's uses, since a Choir is never deleted.
#[cfg(test)]
mod tests {
    use domain::identity::ChoirId;

    use super::*;

    #[test]
    fn a_plan_whose_current_revision_names_a_choir_is_one_use_of_it() {
        const PLAN: &str = "00000000-0000-4000-8000-000000000001";
        const CHOIR: &str = "00000000-0000-4000-8000-000000000002";
        let mut conn = rusqlite::Connection::open_in_memory().expect("database");
        crate::migrations::open_and_migrate(&mut conn, &crate::migrations::bundled())
            .expect("migrate");
        conn.execute_batch("PRAGMA foreign_keys = OFF")
            .expect("pragma");
        let content = ["{\"choir\":\"", CHOIR, "\"}"].concat();
        conn.execute(
            "INSERT INTO mass_plan_revision (id, plan_id, kind, content, content_sha256, \
             created_at) VALUES (?1, ?1, 'creation', ?2, ?3, '2026-12-25T00:00:00.000Z')",
            params![PLAN, content, "0".repeat(64)],
        )
        .expect("revision");
        let tx = conn.transaction().expect("transaction");
        let choir: ChoirId = CHOIR.parse().expect("id");

        let uses = durable_references(&tx, RecordRef::Choir(choir), &PlantedReferences::default());

        let id = PLAN.parse::<MassPlanId>().expect("id").entity();
        let expected = DurableReference::Other {
            kind: "Mass plan",
            id,
        };
        assert_eq!(uses, Ok(vec![expected]));
    }
}
