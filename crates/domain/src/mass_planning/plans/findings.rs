//! What needs attention in a plan. Findings are computed when asked and never
//! stored; their readiness levels arrive with T3.13.

use crate::identity::{MassItemId, MassPlanId};
use crate::mass_planning::celebrations::Celebration;
use crate::mass_planning::plans::error::{MassPlanError, ScheduleError};
use crate::mass_planning::plans::item::PlanItem;
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::model::MassPlan;
use crate::mass_planning::templates::{CelebrationContext, Evaluation, Outcome, Requirement};

/// One thing to look at.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Finding {
    /// The schedule no longer fits the Celebration's date.
    ScheduleMismatch(ScheduleError),
    /// A rule now gives another result than the one the plan holds.
    RuleChanged {
        /// The conditional item.
        item: MassItemId,
        /// The new result.
        now: Evaluation,
    },
    /// Whether the item takes part is not known.
    Unresolved(MassItemId),
    /// The item has a review mark.
    NeedsReview(MassItemId),
    /// A slot that must be filled is empty: a required one that may take part,
    /// or a conditional one that is included.
    EmptySlot(MassItemId),
}

impl MassPlans {
    /// The findings of one plan: the schedule first, then items in order.
    pub fn findings(&self, id: MassPlanId) -> Result<Vec<Finding>, MassPlanError> {
        let plan = self.plan(id)?;
        Ok(plan.findings_under(self.celebration(plan.celebration)?))
    }
}

impl MassPlan {
    pub(super) fn findings_under(&self, celebration: &Celebration) -> Vec<Finding> {
        let context = celebration.context();
        let mut findings = Vec::new();
        if let Err(cause) = self.schedule.check(celebration.details.date) {
            findings.push(Finding::ScheduleMismatch(cause));
        }
        for item in self.items() {
            let id = item.id();
            if let Some(now) = new_result(item, context) {
                findings.push(Finding::RuleChanged { item: id, now });
            }
            let outcome = item.inclusion().effective();
            if outcome == Outcome::Unresolved {
                findings.push(Finding::Unresolved(id));
            }
            if item.needs_review() {
                findings.push(Finding::NeedsReview(id));
            }
            let needed = match item.item().requirement() {
                Requirement::Required => outcome != Outcome::Omitted,
                Requirement::Conditional(_) => outcome == Outcome::Included,
                Requirement::Optional | Requirement::Always => false,
            };
            if needed && item.is_slot() && item.filling().is_none() {
                findings.push(Finding::EmptySlot(id));
            }
        }
        findings
    }
}

/// The rule's result, when it differs from the automatic one the item holds.
pub(super) fn new_result(item: &PlanItem, context: CelebrationContext) -> Option<Evaluation> {
    let Requirement::Conditional(rule) = item.item().requirement() else {
        return None;
    };
    let now = rule.evaluate(context);
    (now.outcome != item.inclusion().automatic().outcome).then_some(now)
}
