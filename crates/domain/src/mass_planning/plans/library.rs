//! The Celebrations and Mass plans of one Parish.

use std::collections::BTreeMap;

use crate::identity::{CelebrationId, MassItemId, MassPlanId, MassSectionId, RevisionId};
use crate::mass_planning::celebrations::{Celebration, CelebrationDetails};
use crate::mass_planning::plans::error::MassPlanError;
use crate::mass_planning::plans::item::PlanItem;
use crate::mass_planning::plans::model::MassPlan;
use crate::mass_sections::{MassSections, SectionError};

/// The Celebrations and Mass plans of one Parish.
///
/// A section or item identity belongs to one plan forever. Editing one plan
/// never changes another, and editing a Celebration changes no plan. Every
/// operation either succeeds or leaves the value unchanged.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MassPlans {
    pub(super) celebrations: BTreeMap<CelebrationId, Celebration>,
    pub(super) plans: BTreeMap<MassPlanId, MassPlan>,
    /// Every section identity and the plan that first used it. An entry is
    /// never removed, because earlier revisions may still name it.
    pub(super) section_ids: BTreeMap<MassSectionId, MassPlanId>,
    /// Item identities, with the same rules as `section_ids`.
    pub(super) item_ids: BTreeMap<MassItemId, MassPlanId>,
}

impl MassPlans {
    /// An empty library.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every Celebration, in identity order.
    pub fn celebrations(&self) -> impl Iterator<Item = &Celebration> {
        self.celebrations.values()
    }

    /// One Celebration.
    pub fn celebration(&self, id: CelebrationId) -> Result<&Celebration, MassPlanError> {
        self.celebrations
            .get(&id)
            .ok_or(MassPlanError::UnknownCelebration(id))
    }

    /// Every plan, in identity order.
    pub fn plans(&self) -> impl Iterator<Item = &MassPlan> {
        self.plans.values()
    }

    /// The plans of one Celebration, in identity order.
    pub fn plans_of(&self, celebration: CelebrationId) -> impl Iterator<Item = &MassPlan> {
        self.plans()
            .filter(move |plan| plan.celebration == celebration)
    }

    /// One plan.
    pub fn plan(&self, id: MassPlanId) -> Result<&MassPlan, MassPlanError> {
        self.plans.get(&id).ok_or(MassPlanError::UnknownPlan(id))
    }

    /// The title a plan's title Cue shows.
    pub fn title_of(&self, id: MassPlanId) -> Result<&str, MassPlanError> {
        let plan = self.plan(id)?;
        match &plan.title_cue.title {
            Some(title) => Ok(title),
            None => Ok(&self.celebration(plan.celebration)?.details.title),
        }
    }

    /// Creates a Celebration with no plans.
    pub fn create_celebration(
        &mut self,
        id: CelebrationId,
        revision: RevisionId,
        details: CelebrationDetails,
    ) -> Result<&Celebration, MassPlanError> {
        if self.celebrations.contains_key(&id) {
            return Err(MassPlanError::DuplicateCelebration(id));
        }
        details.check()?;
        let celebration = Celebration {
            id,
            revision,
            details,
        };
        Ok(self.celebrations.entry(id).or_insert(celebration))
    }

    /// Replaces a Celebration's description as a new revision, changing no
    /// plan (Decision 90). Returns the plans whose findings changed.
    pub fn edit_celebration(
        &mut self,
        id: CelebrationId,
        revision: RevisionId,
        details: CelebrationDetails,
    ) -> Result<Vec<MassPlanId>, MassPlanError> {
        let before = self.celebration(id)?;
        if before.revision == revision {
            return Err(MassPlanError::RevisionUnchanged);
        }
        details.check()?;
        let after = Celebration {
            id,
            revision,
            details,
        };
        let changed = self
            .plans_of(id)
            .filter(|plan| plan.findings_under(before) != plan.findings_under(&after))
            .map(MassPlan::id)
            .collect();
        self.celebrations.insert(id, after);
        Ok(changed)
    }

    /// Adds a plan whose content has been checked, after checking identities.
    pub(super) fn insert(&mut self, plan: MassPlan) -> Result<&MassPlan, MassPlanError> {
        let id = plan.id;
        if self.plans.contains_key(&id) {
            return Err(MassPlanError::DuplicatePlan(id));
        }
        self.check_identities(id, &plan.sections)?;
        self.reserve_identities(id, &plan.sections);
        Ok(self.plans.entry(id).or_insert(plan))
    }

    /// Refuses a section or item identity that another plan has used.
    pub(super) fn check_identities(
        &self,
        own: MassPlanId,
        sections: &MassSections<PlanItem>,
    ) -> Result<(), MassPlanError> {
        let other = |holder: Option<&MassPlanId>| holder.is_some_and(|holder| *holder != own);
        for section in sections.sections() {
            if other(self.section_ids.get(&section.id())) {
                let error = SectionError::DuplicateSection(section.id());
                return Err(MassPlanError::Section(error));
            }
            for item in section.items() {
                if other(self.item_ids.get(&item.id())) {
                    let error = SectionError::DuplicateItem(item.id());
                    return Err(MassPlanError::Section(error));
                }
            }
        }
        Ok(())
    }

    pub(super) fn reserve_identities(
        &mut self,
        own: MassPlanId,
        sections: &MassSections<PlanItem>,
    ) {
        for section in sections.sections() {
            self.section_ids.insert(section.id(), own);
            self.item_ids
                .extend(section.items().iter().map(|item| (item.id(), own)));
        }
    }
}
