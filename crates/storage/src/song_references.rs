//! Durable references to Song Library records.
//!
//! A Song or Arrangement may be named by records outside the Library: Mass
//! templates, Mass plans, immutable Presentation snapshots and Celebration
//! packages. [`durable_references`] returns the templates that link it and the
//! test planted references held in the worker's memory. Later tasks add the
//! Mass-plan, snapshot and package queries here; the deletion review and the
//! delete transaction already call this one lookup (Decision 2).

use domain::identity::MassTemplateId;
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
    references.sort();
    references.dedup();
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
