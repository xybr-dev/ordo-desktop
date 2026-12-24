//! Rebuilding stored Celebrations and Mass plans, all or nothing.

use crate::identity::{CelebrationId, MassItemId, MassPlanId, MassSectionId, RevisionId};
use crate::mass_planning::celebrations::HydrateCelebration;
use crate::mass_planning::plans::error::{MassPlanError, PlanHydrationError, PlanRecord};
use crate::mass_planning::plans::item::PlanItem;
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::links::EntryRevisions;
use crate::mass_planning::plans::model::{
    MassPlan, PlanDetails, Schedule, TemplateProvenance, TitleCue,
};
use crate::mass_sections::{MassSections, SectionError};
use crate::song_library::{ArchiveState, Language, canonical};

/// One stored plan to rebuild. Its items were checked when they were built.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HydratePlan {
    /// The stored identity.
    pub id: MassPlanId,
    /// The revision that saved it.
    pub revision: RevisionId,
    /// The Celebration it belongs to.
    pub celebration: CelebrationId,
    /// When it is held. A later Celebration edit may have left it outside the
    /// allowed days, so it is not checked against the date.
    pub schedule: Schedule,
    /// The primary language.
    pub language: String,
    /// The description.
    pub details: PlanDetails,
    /// The template it was made from.
    pub template: Option<TemplateProvenance>,
    /// The title Cue.
    pub title_cue: TitleCue,
    /// The sections and items.
    pub sections: MassSections<PlanItem>,
    /// The bound revision of each entry the items follow.
    pub bindings: EntryRevisions,
    /// Whether it was archived on its own.
    pub archive_state: ArchiveState,
}

impl From<&MassPlan> for HydratePlan {
    fn from(plan: &MassPlan) -> Self {
        Self {
            id: plan.id,
            revision: plan.revision,
            celebration: plan.celebration,
            schedule: plan.schedule,
            language: plan.language.to_owned(),
            details: plan.details.clone(),
            template: plan.template,
            title_cue: plan.title_cue.clone(),
            sections: plan.sections.clone(),
            bindings: plan.bindings.clone(),
            archive_state: plan.archive,
        }
    }
}

/// The section and item identities one plan has ever used, dropped ones
/// included.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HydrateReservedPlan {
    /// The plan that owns them.
    pub plan: MassPlanId,
    /// Every section identity it has used.
    pub sections: Vec<MassSectionId>,
    /// Every item identity it has used.
    pub items: Vec<MassItemId>,
}

impl MassPlans {
    /// Rebuilds a library from stored records.
    ///
    /// `reserved` restores the identities earlier revisions used. An entry may
    /// name a plan that is not in `plans`, so that a damaged one keeps its
    /// identities.
    pub fn hydrate(
        celebrations: Vec<HydrateCelebration>,
        plans: Vec<HydratePlan>,
        reserved: Vec<HydrateReservedPlan>,
    ) -> Result<Self, PlanHydrationError> {
        let mut library = Self::new();
        for stored in reserved {
            let record = PlanRecord::Plan(stored.plan);
            library
                .reserve_stored(&stored)
                .map_err(|error| PlanHydrationError {
                    record,
                    cause: MassPlanError::Section(error),
                })?;
        }
        for stored in celebrations {
            let record = PlanRecord::Celebration(stored.id);
            library
                .create_celebration(stored.id, stored.revision, stored.details)
                .map_err(|cause| PlanHydrationError { record, cause })?;
            if let Some(celebration) = library.celebrations.get_mut(&stored.id) {
                celebration.archive = stored.archive_state;
            }
        }
        for stored in plans {
            let record = PlanRecord::Plan(stored.id);
            library
                .insert_stored(stored)
                .map_err(|cause| PlanHydrationError { record, cause })?;
        }
        Ok(library)
    }

    fn reserve_stored(&mut self, stored: &HydrateReservedPlan) -> Result<(), SectionError> {
        let owner = stored.plan;
        for section in &stored.sections {
            if *self.section_ids.entry(*section).or_insert(owner) != owner {
                return Err(SectionError::DuplicateSection(*section));
            }
        }
        for item in &stored.items {
            if *self.item_ids.entry(*item).or_insert(owner) != owner {
                return Err(SectionError::DuplicateItem(*item));
            }
        }
        Ok(())
    }

    fn insert_stored(&mut self, stored: HydratePlan) -> Result<(), MassPlanError> {
        self.celebration(stored.celebration)?;
        let Some(language) = canonical(&stored.language).map(Language::name) else {
            return Err(MassPlanError::UnlistedLanguage(stored.language));
        };
        stored.details.check()?;
        stored.title_cue.check()?;
        self.insert(MassPlan {
            id: stored.id,
            revision: stored.revision,
            celebration: stored.celebration,
            schedule: stored.schedule,
            language,
            details: stored.details,
            template: stored.template,
            title_cue: stored.title_cue,
            sections: stored.sections,
            bindings: stored.bindings,
            archive: stored.archive_state,
        })?;
        Ok(())
    }
}
