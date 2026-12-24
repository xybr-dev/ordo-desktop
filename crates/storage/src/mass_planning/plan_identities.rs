//! The section and item identities Mass plans have used, one row each.
//!
//! An identity belongs to the plan and the kind its row names while that plan
//! is stored. Rows are removed only when their plan is deleted, so removed
//! items and damaged plans keep theirs. A plan whose current content uses an
//! identity its rows do not give it is damaged.

use std::collections::{BTreeMap, BTreeSet};

use domain::identity::{MassItemId, MassPlanId, MassSectionId};
use domain::mass_planning::{HydrateReservedPlan, MassPlanError};
use domain::mass_sections::SectionError;
use rusqlite::{OptionalExtension, Transaction, params};

use super::MassPlanContent;
use crate::parish_store::write::{WriteSteps, write};
use crate::{StorageError, map_error};

const SECTION: &str = "section";
const ITEM: &str = "item";

/// One identity a plan's content uses.
pub(super) struct Used {
    id: String,
    kind: &'static str,
    /// The refusal when the identity is not this plan's to use.
    taken: SectionError,
}

fn used(content: &MassPlanContent) -> Vec<Used> {
    let mut used = Vec::new();
    for section in content.sections.sections() {
        let id = section.id();
        used.push(Used {
            id: id.to_string(),
            kind: SECTION,
            taken: SectionError::DuplicateSection(id),
        });
        for item in section.items() {
            let id = item.id();
            used.push(Used {
                id: id.to_string(),
                kind: ITEM,
                taken: SectionError::DuplicateItem(id),
            });
        }
    }
    used
}

/// Whether the rows give `plan` every identity `content` uses.
pub(super) fn owned(
    tx: &Transaction<'_>,
    plan: MassPlanId,
    content: &MassPlanContent,
) -> Result<bool, StorageError> {
    let mut statement = tx
        .prepare_cached("SELECT id, kind FROM mass_plan_identity WHERE plan_id = ?1")
        .map_err(map_error)?;
    let mut rows = statement
        .query(params![plan.to_string()])
        .map_err(map_error)?;
    let mut own = BTreeSet::new();
    while let Some(row) = rows.next().map_err(map_error)? {
        // A row that cannot be read gives the plan nothing.
        if let (Ok(id), Ok(kind)) = (row.get::<_, String>(0), row.get::<_, String>(1)) {
            own.insert((id, kind));
        }
    }
    Ok(used(content)
        .into_iter()
        .all(|used| own.contains(&(used.id, used.kind.to_owned()))))
}

/// The identities of `content` that have no row yet. Refuses one that another
/// plan, or the other kind, owns. `own` is `None` for a new plan.
pub(super) fn unclaimed(
    tx: &Transaction<'_>,
    own: Option<MassPlanId>,
    content: &MassPlanContent,
) -> Result<Vec<Used>, StorageError> {
    let own = own.map(|id| id.to_string());
    let mut statement = tx
        .prepare_cached("SELECT plan_id, kind FROM mass_plan_identity WHERE id = ?1")
        .map_err(map_error)?;
    let mut seen = BTreeSet::new();
    let mut unclaimed = Vec::new();
    for used in used(content) {
        let row = statement
            .query_row(params![used.id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .optional()
            .map_err(map_error)?;
        let free = match &row {
            Some((plan, kind)) => own.as_ref() == Some(plan) && kind == used.kind,
            None => true,
        };
        // One row per identity, so content cannot use one as both kinds.
        if !free || !seen.insert(used.id.clone()) {
            let error = MassPlanError::Section(used.taken);
            return Err(StorageError::MassPlanRefused(error));
        }
        if row.is_none() {
            unclaimed.push(used);
        }
    }
    Ok(unclaimed)
}

/// Gives `plan` the identities [`unclaimed`] found, in the revision's
/// transaction.
pub(super) fn claim(
    tx: &Transaction<'_>,
    steps: &mut WriteSteps,
    plan: MassPlanId,
    unclaimed: &[Used],
) -> Result<(), StorageError> {
    for used in unclaimed {
        write(
            tx,
            steps,
            "INSERT INTO mass_plan_identity (id, plan_id, kind) VALUES (?1, ?2, ?3)",
            params![used.id, plan.to_string(), used.kind],
        )?;
    }
    Ok(())
}

/// Every plan's identities. A row that cannot be read is left out.
pub(super) fn reserved(tx: &Transaction<'_>) -> Result<Vec<HydrateReservedPlan>, StorageError> {
    let mut statement = tx
        .prepare("SELECT plan_id, id, kind FROM mass_plan_identity ORDER BY plan_id, id")
        .map_err(map_error)?;
    let mut rows = statement.query([]).map_err(map_error)?;
    let mut reserved = BTreeMap::new();
    while let Some(row) = rows.next().map_err(map_error)? {
        let (Ok(plan), Ok(id), Ok(kind)) = (
            row.get::<_, String>(0),
            row.get::<_, String>(1),
            row.get::<_, String>(2),
        ) else {
            continue;
        };
        let Ok(plan) = plan.parse::<MassPlanId>() else {
            continue;
        };
        let entry = reserved.entry(plan).or_insert_with(|| HydrateReservedPlan {
            plan,
            sections: Vec::new(),
            items: Vec::new(),
        });
        match kind.as_str() {
            SECTION => entry.sections.extend(id.parse::<MassSectionId>().ok()),
            ITEM => entry.items.extend(id.parse::<MassItemId>().ok()),
            _ => {}
        }
    }
    Ok(reserved.into_values().collect())
}
