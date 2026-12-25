//! Reuse of several plans for another Celebration, as one step (Decision 288).

use crate::identity::{CelebrationId, EntityId, MassItemId, MassPlanId, RevisionId};
use crate::mass_planning::celebrations::CelebrationDetails;
use crate::mass_planning::items::PlanItem;
use crate::mass_planning::plans::derive::NotCopied;
use crate::mass_planning::plans::error::MassPlanError;
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::model::NewPlan;

/// The Celebration that reused plans go to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReuseTarget {
    /// One the Parish has.
    Existing(CelebrationId),
    /// One made in the same step.
    New {
        /// Its identity.
        id: CelebrationId,
        /// Its first revision.
        revision: RevisionId,
        /// Its description.
        details: CelebrationDetails,
    },
}

/// One plan to reuse.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanReuse {
    /// The plan to copy.
    pub source: MassPlanId,
    /// The revision of it that the operator was shown.
    pub shown: RevisionId,
    /// What the new plan is given.
    pub new: NewPlan,
}

/// What became of one source. The old Celebration, schedule and history never
/// cross, so they are not listed.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReuseSummary {
    /// How many items were copied: all the source has.
    pub copied: usize,
    /// The new plan's items with a review mark, in order.
    pub needs_review: Vec<MassItemId>,
    /// What stays behind.
    pub not_copied: Vec<NotCopied>,
}

impl MassPlans {
    /// Reuses several plans for one Celebration, all or none, each by the rules
    /// of [`Self::reuse`]. Returns their summaries in the order asked.
    ///
    /// Refused when no plan is named, and when a source is no longer at the
    /// revision shown.
    pub fn reuse_together(
        &mut self,
        target: ReuseTarget,
        plans: Vec<PlanReuse>,
        mut new_id: impl FnMut() -> EntityId,
    ) -> Result<Vec<ReuseSummary>, MassPlanError> {
        if plans.is_empty() {
            return Err(MassPlanError::NothingToReuse);
        }
        let mut after = self.clone();
        let target = match target {
            ReuseTarget::Existing(id) => id,
            ReuseTarget::New {
                id,
                revision,
                details,
            } => after.create_celebration(id, revision, details)?.id(),
        };
        let mut summaries = Vec::with_capacity(plans.len());
        for PlanReuse { source, shown, new } in plans {
            let old = self.plan(source)?;
            if old.revision != shown {
                return Err(MassPlanError::StaleSource(source));
            }
            let made =
                after
                    .reuse(source, target, new, &mut new_id)
                    .map_err(|error| match error {
                        MassPlanError::Schedule(cause) => {
                            MassPlanError::ReuseSchedule { source, cause }
                        }
                        other => other,
                    })?;
            let own_title = old.title_cue.title.is_some();
            summaries.push(ReuseSummary {
                copied: made.items().count(),
                needs_review: made
                    .items()
                    .filter(|item| item.needs_review())
                    .map(PlanItem::id)
                    .collect(),
                not_copied: own_title
                    .then_some(NotCopied::TitleText)
                    .into_iter()
                    .collect(),
            });
        }
        *self = after;
        Ok(summaries)
    }
}
