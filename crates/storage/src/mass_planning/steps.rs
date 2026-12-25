//! Reuse of several plans in one step, and Undo of a step that made plans
//! (Decision 288).
//!
//! Each is one transaction: it does everything or nothing.

use std::collections::BTreeMap;

use domain::identity::{CelebrationId, EntityId, MassPlanId, RevisionId};
use domain::mass_planning::{
    CelebrationDetails, HydrateCelebration, HydratePlan, MassPlans, NewChoir, NewPlan, NewText,
    PlanReuse, ReuseSummary, ReuseTarget, Schedule,
};
use rusqlite::TransactionBehavior;

use super::{
    CelebrationRecord, MassPlanContent, MassPlanRecord, archive, celebrations, plan_read,
    plan_write, rows,
};
use crate::parish_store::write::WriteSteps;
use crate::worker::Core;
use crate::{StorageError, map_error};

/// The Celebration that reused plans go to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReuseInto {
    /// One that is stored.
    Existing(CelebrationId),
    /// One made in the same step.
    New(CelebrationDetails),
}

/// One stored plan to reuse and what its copy is given.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassPlanReuse {
    pub source: MassPlanId,
    /// The revision of the source that the operator was shown.
    pub shown: RevisionId,
    pub schedule: Schedule,
    pub choir: NewChoir,
    pub presider: NewText,
    pub location: NewText,
}

/// What reusing plans in one step made.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReusedMassPlans {
    /// The Celebration the plans went to.
    pub celebration: CelebrationRecord,
    /// The new plans with their summaries, in the order asked.
    pub plans: Vec<(MassPlanRecord, ReuseSummary)>,
    pub made: MadeInStep,
}

/// What one step made, each at its creation revision.
///
/// Only the operations that make plans return one, so that Undo can never be
/// pointed at another plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MadeInStep {
    celebration: Option<(CelebrationId, RevisionId)>,
    plans: Vec<(MassPlanId, RevisionId)>,
}

impl MadeInStep {
    /// `celebration` is one the step made. All records are as just created.
    pub(super) fn new<'a>(
        celebration: Option<&CelebrationRecord>,
        plans: impl IntoIterator<Item = &'a MassPlanRecord>,
    ) -> Self {
        Self {
            celebration: celebration
                .map(|made| (made.celebration.id(), made.celebration.revision())),
            plans: plans
                .into_iter()
                .map(|made| (made.plan.id(), made.plan.revision()))
                .collect(),
        }
    }
}

/// Names the source of an error that does not say which plan it is about.
fn of_source(plan: MassPlanId, error: StorageError) -> StorageError {
    match error {
        StorageError::RevisionIntegrity { .. } | StorageError::MissingReference { .. } => {
            StorageError::ReuseSource {
                plan,
                error: Box::new(error),
            }
        }
        other => other,
    }
}

impl Core {
    pub(super) fn reuse_mass_plans(
        &mut self,
        into: ReuseInto,
        reuses: Vec<MassPlanReuse>,
    ) -> Result<ReusedMassPlans, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let mut sources = BTreeMap::new();
        let mut known = BTreeMap::new();
        for reuse in &reuses {
            let source = plan_read::record(&tx, reuse.source)
                .map_err(|error| of_source(reuse.source, error))?
                .plan;
            let old = celebrations::record(&tx, source.celebration())?.celebration;
            known.insert(old.id(), HydrateCelebration::from(&old));
            sources.insert(source.id(), HydratePlan::from(&source));
        }
        let (celebration, is_new) = match into {
            ReuseInto::Existing(id) => {
                let found = celebrations::require_known(&tx, id)?;
                archive::require_active_celebration(&tx, id)?;
                (found, false)
            }
            ReuseInto::New(details) => {
                let made = celebrations::insert_celebration(&tx, ids, &mut steps, &details, at)?;
                (made, true)
            }
        };
        let target = &celebration.celebration;
        known.insert(target.id(), HydrateCelebration::from(target));

        let refused = StorageError::MassPlanRefused;
        let mut library = MassPlans::hydrate(
            known.into_values().collect(),
            sources.into_values().collect(),
            Vec::new(),
        )
        .map_err(|error| refused(error.cause))?;
        let mut fresh = || EntityId::from_random_bytes(ids.next_bytes());
        // Storage gives each plan its own identity and revision at the insert.
        let plans: Vec<_> = reuses
            .into_iter()
            .map(|reuse| PlanReuse {
                source: reuse.source,
                shown: reuse.shown,
                new: NewPlan {
                    id: MassPlanId::from_entity(fresh()),
                    revision: RevisionId::from_entity(fresh()),
                    schedule: reuse.schedule,
                    choir: reuse.choir,
                    presider: reuse.presider,
                    location: reuse.location,
                },
            })
            .collect();
        let drafts: Vec<_> = plans
            .iter()
            .map(|plan| (plan.source, plan.new.id))
            .collect();
        let summaries = library
            .reuse_together(ReuseTarget::Existing(target.id()), plans, &mut fresh)
            .map_err(refused)?;

        let mut made = Vec::with_capacity(drafts.len());
        for ((source, draft), summary) in drafts.into_iter().zip(summaries) {
            let content = MassPlanContent::from(library.plan(draft).map_err(refused)?);
            let stored = plan_write::insert_plan(&tx, ids, &mut steps, target, content, at)
                .map_err(|error| of_source(source, error))?;
            made.push((stored, summary));
        }
        tx.commit().map_err(map_error)?;
        let step = MadeInStep::new(
            is_new.then_some(&celebration),
            made.iter().map(|(plan, _)| plan),
        );
        Ok(ReusedMassPlans {
            celebration,
            plans: made,
            made: step,
        })
    }

    pub(super) fn undo_making_mass_plans(&mut self, made: MadeInStep) -> Result<(), StorageError> {
        let (conn, _ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        for (id, revision) in made.plans {
            let celebration = plan_read::plan_row(&tx, id)?.celebration;
            archive::require_active_plan(&tx, id, celebration)?;
            rows::require_current(&tx, &plan_read::TABLE, id.entity(), revision)?;
            archive::remove_plan(&tx, &mut steps, id)?;
        }
        if let Some((id, revision)) = made.celebration {
            rows::require_current(&tx, &celebrations::TABLE, id.entity(), revision)?;
            archive::remove_celebration(&tx, &mut steps, id)?;
        }
        tx.commit().map_err(map_error)
    }
}
