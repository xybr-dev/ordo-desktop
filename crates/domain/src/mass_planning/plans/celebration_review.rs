//! What a change to the shared fields of a Celebration does to its Masses,
//! said before it is saved (Decision 82).
//!
//! Saving changes no plan. A rule's new result is offered on each Mass, where
//! the operator takes it, so a review says what the rules would then say and
//! what each item keeps.

use crate::civil::CivilDate;
use crate::identity::{CelebrationId, MassItemId, MassPlanId, RevisionId};
use crate::mass_planning::celebrations::{Celebration, CelebrationDetails};
use crate::mass_planning::plans::error::{MassPlanError, ScheduleError};
use crate::mass_planning::plans::findings::new_result;
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::model::MassPlan;
use crate::mass_planning::templates::{Evaluation, Inclusion, Requirement};

/// One field that every Mass of a Celebration shares.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SharedField {
    /// The liturgical date.
    Date,
    /// The title.
    Title,
    /// The season.
    Season,
    /// The liturgical color.
    Color,
    /// The kind of day.
    Day,
    /// The applicability tags.
    Tags,
}

/// What a change does to one conditional item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuleChange {
    /// The item.
    pub item: MassItemId,
    /// What its rule says of the Celebration as it is.
    pub before: Evaluation,
    /// What it says after the change.
    pub after: Evaluation,
    /// What the item holds, before and after: the result it took last, and the
    /// operator's own choice.
    pub held: Inclusion,
}

/// What a change does to one Mass.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassReview {
    /// The Mass.
    pub plan: MassPlanId,
    /// The revision that was looked at.
    pub revision: RevisionId,
    /// Why its schedule does not fit the Celebration as it is.
    pub misfit_before: Option<ScheduleError>,
    /// Why it does not fit after the change.
    pub misfit_after: Option<ScheduleError>,
    /// Whether it is past, as History lists it, while the Celebration is as it
    /// is.
    pub past_before: bool,
    /// Whether it is past after the change.
    pub past_after: bool,
    /// The items whose rule has something new to say, in order.
    pub rules: Vec<RuleChange>,
    /// Which of the date and title its title Cue then shows anew.
    pub title_cue: Vec<SharedField>,
}

impl MassReview {
    /// Whether the change does anything to this Mass.
    pub fn is_affected(&self) -> bool {
        self.misfit_before != self.misfit_after
            || self.past_before != self.past_after
            || !self.rules.is_empty()
            || !self.title_cue.is_empty()
    }
}

/// A change to a Celebration that is not saved yet, and what it does. Two
/// reviews are equal only when nothing they were made from has changed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CelebrationReview {
    /// The Celebration.
    pub celebration: CelebrationId,
    /// The revision the review was made from.
    pub revision: RevisionId,
    /// The local date it was made on.
    pub today: CivilDate,
    /// What would be saved.
    pub details: CelebrationDetails,
    /// The fields that change.
    pub fields: Vec<SharedField>,
    /// Every Mass that is not archived, past ones included, in identity order.
    pub masses: Vec<MassReview>,
}

impl CelebrationReview {
    /// The Masses the change does something to.
    pub fn affected(&self) -> impl Iterator<Item = &MassReview> {
        self.masses.iter().filter(|mass| mass.is_affected())
    }
}

impl CelebrationDetails {
    /// The fields in which `other` differs.
    pub fn changed_fields(&self, other: &Self) -> Vec<SharedField> {
        [
            (SharedField::Date, self.date != other.date),
            (SharedField::Title, self.title != other.title),
            (SharedField::Season, self.season != other.season),
            (SharedField::Color, self.color != other.color),
            (SharedField::Day, self.day != other.day),
            (SharedField::Tags, self.tags != other.tags),
        ]
        .into_iter()
        .filter_map(|(field, changed)| changed.then_some(field))
        .collect()
    }

    /// These details made over `current` instead of over `base`: only what
    /// differs from `base` is kept, so that a change made meanwhile stays.
    pub fn rebased(&self, base: &Self, current: &Self) -> Self {
        let mut rebased = current.clone();
        for field in base.changed_fields(self) {
            match field {
                SharedField::Date => rebased.date = self.date,
                SharedField::Title => rebased.title.clone_from(&self.title),
                SharedField::Season => rebased.season = self.season,
                SharedField::Color => rebased.color = self.color,
                SharedField::Day => rebased.day = self.day,
                SharedField::Tags => rebased.tags = self.rebased_tags(base, current),
            }
        }
        rebased
    }

    /// The tags of `current`, less those removed here and with those added.
    fn rebased_tags(&self, base: &Self, current: &Self) -> Vec<String> {
        let removed = |tag: &String| base.tags.contains(tag) && !self.tags.contains(tag);
        let held = current.tags.iter().filter(|tag| !removed(tag));
        let mut tags: Vec<String> = held.cloned().collect();
        for tag in self.tags.iter().filter(|tag| !base.tags.contains(tag)) {
            // Both sides may have added it.
            if Self::check_tag(&tags, tag).is_ok() {
                tags.push(tag.clone());
            }
        }
        tags
    }
}

impl MassPlans {
    /// What [`Self::edit_celebration`] would do with `details`, changing
    /// nothing. `today` is the local date, which tells what is past.
    pub fn review_celebration(
        &self,
        id: CelebrationId,
        details: CelebrationDetails,
        today: CivilDate,
    ) -> Result<CelebrationReview, MassPlanError> {
        let before = self.celebration(id)?;
        self.check_celebration_active(id)?;
        details.check()?;
        let after = Celebration {
            details,
            ..before.clone()
        };
        let fields = before.details.changed_fields(&after.details);
        let masses = self
            .plans_of(id)
            .filter(|plan| !plan.archive.is_archived())
            .map(|plan| plan.reviewed_under(before, &after, &fields, today))
            .collect();
        Ok(CelebrationReview {
            celebration: id,
            revision: before.revision,
            today,
            details: after.details,
            fields,
            masses,
        })
    }

    /// The Celebration of `review` with its change made, and its Masses, to be
    /// read and never saved. `None` when the Celebration has changed since.
    pub fn after_review(&self, review: &CelebrationReview) -> Option<Self> {
        let id = review.celebration;
        let before = self.celebration(id).ok()?;
        if before.revision != review.revision || before.archive.is_archived() {
            return None;
        }
        let after = Celebration {
            details: review.details.clone(),
            ..before.clone()
        };
        let plans = self.plans_of(id).map(|plan| (plan.id, plan.clone()));
        Some(Self {
            celebrations: [(id, after)].into(),
            plans: plans.collect(),
            ..Self::default()
        })
    }
}

impl MassPlan {
    fn reviewed_under(
        &self,
        before: &Celebration,
        after: &Celebration,
        fields: &[SharedField],
        today: CivilDate,
    ) -> MassReview {
        let (old, new) = (before.context(), after.context());
        let rules = self
            .items()
            .filter(|item| new_result(item, old) != new_result(item, new))
            .filter_map(|item| {
                let Requirement::Conditional(rule) = item.requirement() else {
                    return None;
                };
                Some(RuleChange {
                    item: item.id(),
                    before: rule.evaluate(old),
                    after: rule.evaluate(new),
                    held: item.inclusion(),
                })
            })
            .collect();
        let shown = |field: &SharedField| match field {
            SharedField::Date => true,
            SharedField::Title => self.title_cue.title.is_none(),
            _ => false,
        };
        let title_cue = match self.title_cue.enabled {
            true => fields.iter().copied().filter(shown).collect(),
            false => Vec::new(),
        };
        MassReview {
            plan: self.id,
            revision: self.revision,
            misfit_before: self.schedule.check(before.details.date).err(),
            misfit_after: self.schedule.check(after.details.date).err(),
            past_before: before.is_past(today),
            past_after: after.is_past(today),
            rules,
            title_cue,
        }
    }
}
