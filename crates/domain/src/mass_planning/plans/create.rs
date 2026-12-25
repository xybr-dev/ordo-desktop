//! The ways of making a plan. Every one returns a plan with new section and
//! item identities that shares nothing with its source.

use crate::identity::{CelebrationId, EntityId, MassPlanId, MassSectionId};
use crate::mass_planning::celebrations::Celebration;
use crate::mass_planning::items::PlanItem;
use crate::mass_planning::plans::derive::is_operators;
use crate::mass_planning::plans::error::MassPlanError;
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::links::{EntryRevisions, bind};
use crate::mass_planning::plans::model::{
    MassPlan, NewPlan, ParishDefaults, PlanDetails, TemplateProvenance, TitleCue,
};
use crate::mass_planning::templates::{
    CopiedStructure, Inclusion, InstantiateError, MassTemplate, Requirement,
};
use crate::mass_sections::{MassSections, SectionDraft, default_sections};
use crate::song_library::{ArchiveState, Language, canonical};

impl MassPlans {
    /// A plan copied from a template, in the template's language. Each linked
    /// entry is bound to its revision in `latest`.
    pub fn create_from_template(
        &mut self,
        celebration: CelebrationId,
        new: NewPlan,
        template: &MassTemplate,
        defaults: &ParishDefaults,
        latest: &EntryRevisions,
        new_id: impl FnMut() -> EntityId,
    ) -> Result<&MassPlan, MassPlanError> {
        if template.is_archived() {
            return Err(MassPlanError::ArchivedTemplate(template.id()));
        }
        let context = self.check_new(celebration, &new)?.context();
        defaults.check()?;
        let copy = template.instantiate(context, new_id).map_err(
            |InstantiateError::DuplicateIdentity(id)| MassPlanError::DuplicateIdentity(id),
        )?;
        let sections = plan_sections(&copy)?;
        let bindings = bind(&EntryRevisions::new(), &sections, latest)?;
        let mut details = PlanDetails {
            presider: defaults.presider.clone(),
            location: defaults.location.clone(),
            response_header: copy.response_header,
            psalm_header: copy.psalm_header,
            ..PlanDetails::default()
        };
        new.apply(&mut details);
        self.insert(MassPlan {
            id: new.id,
            revision: new.revision,
            celebration,
            schedule: new.schedule,
            language: template.language(),
            details,
            template: Some(TemplateProvenance {
                template: copy.template,
                revision: copy.revision,
            }),
            title_cue: TitleCue::default(),
            sections,
            bindings,
            archive: ArchiveState::Active,
        })
    }

    /// A plan with the six default sections and no items.
    pub fn create_empty(
        &mut self,
        celebration: CelebrationId,
        new: NewPlan,
        language: &str,
        defaults: &ParishDefaults,
        mut new_id: impl FnMut() -> EntityId,
    ) -> Result<&MassPlan, MassPlanError> {
        self.check_new(celebration, &new)?;
        defaults.check()?;
        let Some(language) = canonical(language).map(Language::name) else {
            return Err(MassPlanError::UnlistedLanguage(language.to_owned()));
        };
        let ids = std::array::from_fn(|_| MassSectionId::from_entity(new_id()));
        let sections = default_sections(ids).map_err(MassPlanError::Section)?;
        let mut details = PlanDetails {
            presider: defaults.presider.clone(),
            location: defaults.location.clone(),
            ..PlanDetails::default()
        };
        new.apply(&mut details);
        self.insert(MassPlan {
            id: new.id,
            revision: new.revision,
            celebration,
            schedule: new.schedule,
            language,
            details,
            template: None,
            title_cue: TitleCue::default(),
            sections,
            bindings: EntryRevisions::new(),
            archive: ArchiveState::Active,
        })
    }

    /// Duplicate for another Mass in the same language: a complete copy under
    /// the same Celebration, review marks included (Decision 81).
    pub fn duplicate(
        &mut self,
        source: MassPlanId,
        new: NewPlan,
        new_id: impl FnMut() -> EntityId,
    ) -> Result<&MassPlan, MassPlanError> {
        let source = self.plan(source)?;
        self.check_new(source.celebration, &new)?;
        let sections = source
            .sections
            .copy_with(new_id, |item, id| item.with_id(id))
            .map_err(MassPlanError::DuplicateIdentity)?;
        let mut details = source.details.clone();
        new.apply(&mut details);
        self.insert(MassPlan {
            id: new.id,
            revision: new.revision,
            celebration: source.celebration,
            schedule: new.schedule,
            language: source.language,
            details,
            template: source.template,
            title_cue: source.title_cue.clone(),
            sections,
            bindings: source.bindings.clone(),
            archive: ArchiveState::Active,
        })
    }

    /// Reuse for another Celebration (Decision 36). Every Reading needs review,
    /// as does every item with something written for one Mass (Decision 320),
    /// and seasonal items when the season differs. Rules are worked out again
    /// for the target and the operator's own choices stay.
    pub fn reuse(
        &mut self,
        source: MassPlanId,
        target: CelebrationId,
        new: NewPlan,
        new_id: impl FnMut() -> EntityId,
    ) -> Result<&MassPlan, MassPlanError> {
        let source = self.plan(source)?;
        if source.celebration == target {
            return Err(MassPlanError::SameCelebration);
        }
        let celebration = self.check_new(target, &new)?;
        let context = celebration.context();
        let old_season = self.celebration(source.celebration)?.details.season;
        let season_differs = old_season != celebration.details.season;
        let sections = source
            .sections
            .copy_with(new_id, |item, id| {
                let mut copy = item.with_id(id);
                if copy.is_reading() || is_for_one_mass(item) {
                    copy.set_needs_review(true);
                }
                if let Requirement::Conditional(rule) = item.requirement() {
                    let mut inclusion = Inclusion::new(rule.evaluate(context));
                    inclusion.set_override(item.inclusion().operator());
                    copy.set_inclusion(inclusion);
                    if season_differs && !rule.seasons().is_empty() {
                        copy.set_needs_review(true);
                    }
                }
                copy
            })
            .map_err(MassPlanError::DuplicateIdentity)?;
        let mut details = source.details.clone();
        new.apply(&mut details);
        let bindings = source.bindings.clone();
        self.insert(MassPlan {
            id: new.id,
            revision: new.revision,
            celebration: target,
            schedule: new.schedule,
            language: source.language,
            details,
            template: source.template,
            title_cue: TitleCue {
                enabled: source.title_cue.enabled,
                // The plan's own title names the old occasion.
                title: None,
                appearance: source.title_cue.appearance.clone(),
            },
            sections,
            bindings,
            archive: ArchiveState::Active,
        })
    }

    /// The Celebration a new plan may be added to.
    pub(super) fn check_new(
        &self,
        celebration: CelebrationId,
        new: &NewPlan,
    ) -> Result<&Celebration, MassPlanError> {
        self.check_celebration_active(celebration)?;
        let celebration = self.celebration(celebration)?;
        new.check_texts()?;
        if self.plans.contains_key(&new.id) {
            return Err(MassPlanError::DuplicatePlan(new.id));
        }
        new.schedule
            .check(celebration.details.date)
            .map_err(MassPlanError::Schedule)?;
        Ok(celebration)
    }
}

/// Whether an item holds something written for one Mass, its title included. An
/// item the operator adds always has a title of its own, so the title of one
/// that shows the Library says nothing.
fn is_for_one_mass(item: &PlanItem) -> bool {
    let from_library = item.arrangement().is_some() || item.linked_entry().is_some();
    item.content().has_own_text() || item.own_title() && !(from_library && is_operators(item))
}

/// The plan items of a template copy, under the same identities.
pub(super) fn plan_sections(
    copy: &CopiedStructure,
) -> Result<MassSections<PlanItem>, MassPlanError> {
    let drafts = copy
        .sections
        .sections()
        .iter()
        .map(|section| SectionDraft::new(section.id(), section.label()))
        .collect();
    let mut sections = MassSections::new(drafts).map_err(MassPlanError::Section)?;
    for section in copy.sections.sections() {
        for (index, item) in section.items().iter().enumerate() {
            let item = PlanItem::from_template(item)?;
            sections
                .add_item(section.id(), index, item)
                .map_err(MassPlanError::Section)?;
        }
    }
    Ok(sections)
}
