//! The Celebrations and Mass plans of one Parish.

use std::collections::BTreeMap;

use crate::identity::{
    CelebrationId, MassItemId, MassPlanId, MassSectionId, RevisionId, Timestamp,
};
use crate::mass_planning::celebrations::{Celebration, CelebrationDetails};
use crate::mass_planning::plans::error::{MassPlanError, PlanRecord};
use crate::mass_planning::plans::item::PlanItem;
use crate::mass_planning::plans::links::check_bindings;
use crate::mass_planning::plans::model::MassPlan;
use crate::mass_sections::{MassSections, SectionError};
use crate::song_library::ArchiveState;

/// The Celebrations and Mass plans of one Parish.
///
/// A section or item identity belongs to one plan while that plan exists. Editing one plan
/// never changes another, and editing a Celebration changes no plan. Every
/// operation either succeeds or leaves the value unchanged.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MassPlans {
    pub(super) celebrations: BTreeMap<CelebrationId, Celebration>,
    pub(super) plans: BTreeMap<MassPlanId, MassPlan>,
    /// Every section identity and the plan that first used it. An entry is
    /// removed only with its plan, because earlier revisions may still name it.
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
            archive: ArchiveState::Active,
        };
        Ok(self.celebrations.entry(id).or_insert(celebration))
    }

    /// Replaces a Celebration's description as a new revision, changing no
    /// plan (Decision 90). Returns the unarchived plans whose findings changed.
    pub fn edit_celebration(
        &mut self,
        id: CelebrationId,
        revision: RevisionId,
        details: CelebrationDetails,
    ) -> Result<Vec<MassPlanId>, MassPlanError> {
        let before = self.celebration(id)?;
        self.check_celebration_active(id)?;
        if before.revision == revision {
            return Err(MassPlanError::RevisionUnchanged);
        }
        details.check()?;
        let after = Celebration {
            id,
            revision,
            details,
            archive: ArchiveState::Active,
        };
        let changed = self
            .plans_of(id)
            .filter(|plan| !plan.archive.is_archived())
            .filter(|plan| plan.findings_under(before) != plan.findings_under(&after))
            .map(MassPlan::id)
            .collect();
        self.celebrations.insert(id, after);
        Ok(changed)
    }

    /// Takes a Celebration and all its plans out of use. Not a revision.
    pub fn archive_celebration(
        &mut self,
        id: CelebrationId,
        at: Timestamp,
    ) -> Result<(), MassPlanError> {
        if self.celebration(id)?.archive.is_archived() {
            let record = PlanRecord::Celebration(id);
            return Err(MassPlanError::AlreadyArchived(record));
        }
        self.set_celebration_archive(id, ArchiveState::Archived(at));
        Ok(())
    }

    /// Returns a Celebration to use. Plans archived on their own stay so.
    pub fn unarchive_celebration(&mut self, id: CelebrationId) -> Result<(), MassPlanError> {
        if !self.celebration(id)?.archive.is_archived() {
            let record = PlanRecord::Celebration(id);
            return Err(MassPlanError::NotArchived(record));
        }
        self.set_celebration_archive(id, ArchiveState::Active);
        Ok(())
    }

    /// Removes an archived Celebration that has no plan left. A damaged plan is
    /// not in the library, so storage has the last word.
    pub fn delete_celebration(&mut self, id: CelebrationId) -> Result<(), MassPlanError> {
        if !self.celebration(id)?.archive.is_archived() {
            let record = PlanRecord::Celebration(id);
            return Err(MassPlanError::NotArchived(record));
        }
        if self.plans_of(id).next().is_some() {
            return Err(MassPlanError::CelebrationHasPlans(id));
        }
        self.celebrations.remove(&id);
        Ok(())
    }

    /// Takes one plan out of use. Not a revision.
    pub fn archive_plan(&mut self, id: MassPlanId, at: Timestamp) -> Result<(), MassPlanError> {
        if self.plan(id)?.archive.is_archived() {
            let record = PlanRecord::Plan(id);
            return Err(MassPlanError::AlreadyArchived(record));
        }
        self.set_plan_archive(id, ArchiveState::Archived(at));
        Ok(())
    }

    /// Returns a plan archived on its own. It stays out of use while its
    /// Celebration is archived.
    pub fn unarchive_plan(&mut self, id: MassPlanId) -> Result<(), MassPlanError> {
        if !self.plan(id)?.archive.is_archived() {
            let record = PlanRecord::Plan(id);
            return Err(MassPlanError::NotArchived(record));
        }
        self.set_plan_archive(id, ArchiveState::Active);
        Ok(())
    }

    /// Removes a plan that is archived, by itself or through its Celebration,
    /// and frees the identities it used.
    pub fn delete_plan(&mut self, id: MassPlanId) -> Result<(), MassPlanError> {
        let plan = self.plan(id)?;
        let celebration = self.celebration(plan.celebration)?;
        if !plan.archive.is_archived() && !celebration.archive.is_archived() {
            let record = PlanRecord::Plan(id);
            return Err(MassPlanError::NotArchived(record));
        }
        self.plans.remove(&id);
        self.section_ids.retain(|_, owner| *owner != id);
        self.item_ids.retain(|_, owner| *owner != id);
        Ok(())
    }

    /// Refuses a change to an archived Celebration or a new plan under it.
    pub(super) fn check_celebration_active(&self, id: CelebrationId) -> Result<(), MassPlanError> {
        if self.celebration(id)?.archive.is_archived() {
            let record = PlanRecord::Celebration(id);
            return Err(MassPlanError::Archived(record));
        }
        Ok(())
    }

    fn set_celebration_archive(&mut self, id: CelebrationId, archive: ArchiveState) {
        if let Some(celebration) = self.celebrations.get_mut(&id) {
            celebration.archive = archive;
        }
    }

    fn set_plan_archive(&mut self, id: MassPlanId, archive: ArchiveState) {
        if let Some(plan) = self.plans.get_mut(&id) {
            plan.archive = archive;
        }
    }

    /// Adds a plan whose content has been checked, after checking identities.
    pub(super) fn insert(&mut self, plan: MassPlan) -> Result<&MassPlan, MassPlanError> {
        let id = plan.id;
        if self.plans.contains_key(&id) {
            return Err(MassPlanError::DuplicatePlan(id));
        }
        check_bindings(&plan)?;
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
