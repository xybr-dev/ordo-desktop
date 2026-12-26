//! Copying a settled review into the plans.

use std::collections::BTreeMap;
use std::fmt;

use crate::identity::{CelebrationId, EntityId, MassItemId, MassPlanId, RevisionId};
use crate::mass_planning::{
    EntryRevisions, ItemContent, MassPlan, MassPlanError, MassPlans, PlanItem, ReadingRole,
};

use super::matching::{added_item, role_of, said_by};
use super::review::{Slot, Target, Write};
use super::words::{empty, put_passage, put_said, reading_role};
use super::{EntryPlace, LiturgyDocument, LiturgyReview, PlanReview};

/// Why a review is not copied.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LiturgyApplyError {
    /// Something is left to choose or decide.
    NotSettled,
    /// The date of the Celebration changed after the review was made.
    StaleCelebration(CelebrationId),
    /// The plan changed after the review was made.
    StalePlan(MassPlanId),
    /// The plan refuses the content.
    Plan(MassPlanError),
}

impl From<MassPlanError> for LiturgyApplyError {
    fn from(cause: MassPlanError) -> Self {
        Self::Plan(cause)
    }
}

impl fmt::Display for LiturgyApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSettled => f.write_str("the review still has something to choose or decide"),
            Self::StaleCelebration(id) => {
                write!(f, "Celebration {id} moved; review the file again")
            }
            Self::StalePlan(id) => write!(f, "Mass plan {id} changed; review the file again"),
            Self::Plan(cause) => cause.fmt(f),
        }
    }
}

impl std::error::Error for LiturgyApplyError {}

impl LiturgyReview {
    /// The new content of each chosen plan that gets something, in the order of
    /// [`Self::plans`], each at one new revision. `plans` itself is not changed.
    ///
    /// Refused while something is open, when the Celebration is on another date
    /// than the one reviewed, and when a chosen plan is no longer at the revision
    /// reviewed.
    pub fn apply(
        &self,
        plans: &MassPlans,
        mut new_id: impl FnMut() -> EntityId,
    ) -> Result<Vec<MassPlan>, LiturgyApplyError> {
        let celebration = self.celebration().id().filter(|_| self.is_settled());
        let celebration = celebration.ok_or(LiturgyApplyError::NotSettled)?;
        if Some(plans.celebration(celebration)?.details().date) != self.date {
            return Err(LiturgyApplyError::StaleCelebration(celebration));
        }
        let mut after = plans.clone();
        let mut changed = Vec::new();
        for review in self.plans().iter().filter(|review| review.chosen) {
            if plans.plan(review.plan)?.revision() != review.revision {
                return Err(LiturgyApplyError::StalePlan(review.plan));
            }
            if review.writes.is_empty() {
                continue;
            }
            copy_into(&mut after, review, &self.document, &mut new_id)?;
            changed.push(after.plan(review.plan)?.clone());
        }
        Ok(changed)
    }
}

/// Copies into one plan. Each operation makes a revision, and only the last one
/// leaves here.
fn copy_into(
    plans: &mut MassPlans,
    review: &PlanReview,
    document: &LiturgyDocument,
    new_id: &mut impl FnMut() -> EntityId,
) -> Result<(), MassPlanError> {
    let id = review.plan;
    let mut writes: BTreeMap<Target, Vec<&Write>> = BTreeMap::new();
    for write in &review.writes {
        writes.entry(write.slot.target).or_default().push(write);
    }
    let mut added = Vec::new();
    for (target, writes) in writes {
        let item = match target {
            Target::Item(item) => item,
            Target::Added(entry) => {
                added.push((entry, writes));
                continue;
            }
        };
        let held = plans.plan(id)?.sections().item(item);
        let held = held.ok_or(MassPlanError::UnknownItem(item))?;
        let marked = held.needs_review();
        let mut content = held.content().clone();
        for (_, words) in review.goes.iter().filter(|(of, _)| *of == item) {
            empty(&mut content, *words);
        }
        put(&mut content, &writes, document, new_id);
        let revision = RevisionId::from_entity(new_id());
        match content {
            ItemContent::Reading { reading, .. } => plans.set_reading(id, revision, item, reading),
            ItemContent::Psalm { psalm, .. } => plans.set_psalm(id, revision, item, psalm),
            _ => Err(MassPlanError::ContentNotAllowed(item)),
        }?;
        // Changed words clear the mark and a changed speaker does not, but here
        // the passage decides.
        let marks = marked && !review.reviewed.contains(&item);
        let now = plans.plan(id)?.sections().item(item);
        let now = now.is_some_and(PlanItem::needs_review);
        if now && !marks {
            plans.clear_review(id, RevisionId::from_entity(new_id()), item)?;
        } else if marks && !now {
            plans.mark_for_review(id, RevisionId::from_entity(new_id()), item)?;
        }
    }
    if added.is_empty() {
        return Ok(());
    }
    let mut items = Vec::with_capacity(added.len());
    for (entry, writes) in added {
        let made = added_item(document, entry).zip(role_of(document, entry));
        let (Some((mut content, role)), Some(section)) = (made, review.added.get(&entry)) else {
            continue;
        };
        put(&mut content, &writes, document, new_id);
        let item = MassItemId::from_entity(new_id());
        let item = PlanItem::added(item, title(role).into(), content)?;
        items.push((*section, role, item));
    }
    // A reading links no Library entry, so none has to be bound.
    let latest = EntryRevisions::new();
    let revision = RevisionId::from_entity(new_id());
    plans.edit_sections(id, revision, &latest, |sections| {
        for (section, role, item) in items {
            let held = sections.section(section).map_or(&[][..], |it| it.items());
            let later = |held: &PlanItem| {
                reading_role(held.content()).is_some_and(|held| order(held) > order(role))
            };
            let at = held.iter().position(later).unwrap_or(held.len());
            sections.add_item(section, at, item)?;
        }
        Ok(())
    })
}

fn put(
    content: &mut ItemContent,
    writes: &[&Write],
    document: &LiturgyDocument,
    new_id: &mut impl FnMut() -> EntityId,
) {
    for Write { slot, entries } in writes {
        let Slot { part, .. } = *slot;
        if let [EntryPlace::Reading(at)] = entries.as_slice() {
            if let Some(reading) = document.readings.get(*at) {
                put_passage(content, reading, new_id);
            }
        } else {
            let said: Vec<_> = said_by(document, part, entries).collect();
            put_said(content, part, &said, new_id);
        }
    }
}

/// Where a reading comes among those of a Mass.
fn order(role: ReadingRole) -> u8 {
    match role {
        ReadingRole::FirstReading => 0,
        ReadingRole::ResponsorialPsalm => 1,
        ReadingRole::SecondReading => 2,
        ReadingRole::GospelAcclamation => 3,
        ReadingRole::Gospel => 4,
    }
}

/// The private title an added item starts with.
fn title(role: ReadingRole) -> &'static str {
    match role {
        ReadingRole::FirstReading => "First Reading",
        ReadingRole::ResponsorialPsalm => "Responsorial Psalm",
        ReadingRole::SecondReading => "Second Reading",
        ReadingRole::GospelAcclamation => "Gospel Acclamation",
        ReadingRole::Gospel => "Gospel",
    }
}
