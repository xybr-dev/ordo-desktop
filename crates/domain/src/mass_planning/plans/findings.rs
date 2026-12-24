//! What needs attention in a plan. Findings are computed when asked and never
//! stored; their readiness levels arrive with T3.13.

use crate::identity::{MassItemId, MassPlanId, PsalmVerseId, SectionId, SequenceCueId};
use crate::mass_planning::celebrations::Celebration;
use crate::mass_planning::items::PlanItem;
use crate::mass_planning::plans::error::{MassPlanError, ScheduleError};
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::model::MassPlan;
use crate::mass_planning::templates::{CelebrationContext, Evaluation, Outcome, Requirement};
use crate::reusable_content::{PresentationFinding, ResponseFinding};

/// What is missing from the content of one item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gap {
    /// A Reading has neither title nor reference, or a Song written for this
    /// Mass has no title.
    NoTitle,
    /// The lyrics a Song item holds itself have an empty Sequence.
    EmptySequence,
    /// This section of the lyrics a Song item holds itself is in the Sequence
    /// but has no words.
    NoLyrics(SectionId),
    /// The Reading has no passage, projected or not.
    NoPassage,
    /// The Psalm has no refrain.
    NoRefrain,
    /// The verses are to be projected but there is none.
    NoVerses,
    /// A verse is blank.
    BlankVerse {
        /// The verse.
        verse: PsalmVerseId,
        /// Its position, counted from 0.
        position: usize,
    },
    /// Of a response, or of the exchanges around a Reading.
    Response(ResponseFinding),
    /// Of a General Presentation.
    Presentation(PresentationFinding),
    /// A Cue of a Custom sequence has no words.
    BlankCue {
        /// The Cue.
        cue: SequenceCueId,
        /// Its position, counted from 0.
        position: usize,
    },
}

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
    /// An item that must be filled is empty: a required one that may take part,
    /// or a conditional one that is included.
    EmptySlot(MassItemId),
    /// The content of an item that may take part was started but lacks
    /// something. Nothing is refused for it.
    Incomplete {
        /// The item.
        item: MassItemId,
        /// What it lacks.
        gap: Gap,
    },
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
            let needed = match item.requirement() {
                Requirement::Required | Requirement::Always => outcome != Outcome::Omitted,
                Requirement::Conditional(_) => outcome == Outcome::Included,
                Requirement::Optional => false,
            };
            if needed && item.content().is_empty() {
                findings.push(Finding::EmptySlot(id));
            }
            if outcome != Outcome::Omitted {
                let gaps = item.content().gaps().into_iter();
                findings.extend(gaps.map(|gap| Finding::Incomplete { item: id, gap }));
            }
        }
        findings
    }
}

/// The rule's result, when it differs from the automatic one the item holds.
pub(super) fn new_result(item: &PlanItem, context: CelebrationContext) -> Option<Evaluation> {
    let Requirement::Conditional(rule) = item.requirement() else {
        return None;
    };
    let now = rule.evaluate(context);
    (now.outcome != item.inclusion().automatic().outcome).then_some(now)
}
