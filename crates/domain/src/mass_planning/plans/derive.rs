//! Duplicate for another Mass in another language (Decision 81): the structure
//! comes from a template in that language, and only compatible Songs cross.

use crate::identity::{
    ArrangementId, CelebrationId, EntityId, MassItemId, MassPlanId, RevisionId, ThemeId,
};
use crate::mass_planning::plans::create::plan_sections;
use crate::mass_planning::plans::error::MassPlanError;
use crate::mass_planning::plans::item::{Filling, PlanItem};
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::links::{EntryRevisions, bind};
use crate::mass_planning::plans::model::{
    MassPlan, NewPlan, PlanDetails, TemplateProvenance, TitleCue,
};
use crate::mass_planning::templates::{
    CelebrationContext, InstantiateError, MassTemplate, Outcome, TemplateItemKind,
};
use crate::mass_sections::MassSections;
use crate::projected_header::HeaderChoice;
use crate::song_library::{ArchiveState, match_key};

/// Something of the source that the derived plan will not have. Item
/// identities are the source's. A response or prayer is listed only for its
/// changes for one Mass, since the target template supplies its own
/// (Decision 81).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotCopied {
    /// The private notes.
    Notes,
    /// That the title Cue was turned off. The new plan's is enabled.
    TitleTurnedOff,
    /// The title Cue's own title.
    TitleText,
    /// An item's Theme, header or inclusion choice, or its changes for one
    /// Mass.
    Overrides(MassItemId),
    /// An item with no slot to go to.
    Item(MassItemId),
    /// A Song whose Arrangement is not sung in the target language.
    Arrangement {
        /// The source item.
        item: MassItemId,
        /// Its Arrangement.
        arrangement: ArrangementId,
    },
    /// A reading's reference and text.
    Reading(MassItemId),
}

/// What the operator reads before a derived plan is created.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DerivationSummary {
    /// The Mass Theme, which is kept.
    pub kept_theme: Option<ThemeId>,
    /// The new items that keep a Song.
    pub kept_arrangements: Vec<(MassItemId, ArrangementId)>,
    /// The new slots left to fill.
    pub unfinished: Vec<MassItemId>,
    /// What stays behind.
    pub not_copied: Vec<NotCopied>,
}

/// A derived plan that has not been created yet.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Derivation {
    source: MassPlanId,
    source_revision: RevisionId,
    celebration: CelebrationId,
    /// What the rules were worked out under.
    context: CelebrationContext,
    language: &'static str,
    details: PlanDetails,
    template: TemplateProvenance,
    title_cue: TitleCue,
    sections: MassSections<PlanItem>,
    bindings: EntryRevisions,
    summary: DerivationSummary,
}

impl Derivation {
    /// What will be kept, left to finish and left behind.
    pub fn summary(&self) -> &DerivationSummary {
        &self.summary
    }

    /// The structure the plan will have.
    pub fn sections(&self) -> &MassSections<PlanItem> {
        &self.sections
    }
}

impl MassPlans {
    /// Works out a plan in the template's language from a plan in another one.
    /// `holds_language` says whether an Arrangement is sung in a language;
    /// nothing is created until [`Self::create_derived`]. The template's
    /// Library entries are bound to their revisions in `latest`.
    ///
    /// Song slots are paired by moment, first with first. Other items have a
    /// counterpart when the template holds the same slot role or Library entry.
    pub fn derive(
        &self,
        source: MassPlanId,
        template: &MassTemplate,
        holds_language: impl Fn(ArrangementId, &str) -> bool,
        latest: &EntryRevisions,
        new_id: impl FnMut() -> EntityId,
    ) -> Result<Derivation, MassPlanError> {
        let source = self.plan(source)?;
        if template.is_archived() {
            return Err(MassPlanError::ArchivedTemplate(template.id()));
        }
        let language = template.language();
        if language == source.language {
            return Err(MassPlanError::SameLanguageTemplate);
        }
        let context = self.celebration(source.celebration)?.context();
        let copy = template.instantiate(context, new_id).map_err(
            |InstantiateError::DuplicateIdentity(id)| MassPlanError::DuplicateIdentity(id),
        )?;
        let mut sections = plan_sections(&copy)?;
        let bindings = bind(&EntryRevisions::new(), &sections, latest)?;
        let mut open: Vec<PlanItem> = sections
            .sections()
            .iter()
            .flat_map(|section| section.items().iter().cloned())
            .collect();

        let mut summary = DerivationSummary {
            kept_theme: source.details.theme,
            ..DerivationSummary::default()
        };
        if source.details.notes.is_some() {
            summary.not_copied.push(NotCopied::Notes);
        }
        if source.title_cue.title.is_some() {
            summary.not_copied.push(NotCopied::TitleText);
        }
        if !source.title_cue.enabled {
            summary.not_copied.push(NotCopied::TitleTurnedOff);
        }
        for old in source.items() {
            if matches!(old.item().kind(), TemplateItemKind::ResponsePrayer { .. }) {
                // The template's own takes its place; a change stays behind.
                if old.local().is_some() {
                    summary.not_copied.push(NotCopied::Overrides(old.id()));
                }
                continue;
            }
            let Some(position) = open
                .iter()
                .position(|new| counterparts(old.item().kind(), new.item().kind()))
            else {
                summary.not_copied.push(NotCopied::Item(old.id()));
                continue;
            };
            let mut new = open.remove(position);
            if old.theme().is_some()
                || *old.header() != HeaderChoice::Inherit
                || old.inclusion().operator().is_some()
                || old.local().is_some()
            {
                summary.not_copied.push(NotCopied::Overrides(old.id()));
            }
            match old.filling() {
                Some(&Filling::Arrangement(arrangement))
                    if holds_language(arrangement, language) =>
                {
                    summary.kept_arrangements.push((new.id(), arrangement));
                    new.set_filling(Some(Filling::Arrangement(arrangement)))?;
                    sections.replace_item(new).map_err(MassPlanError::Section)?;
                }
                Some(&Filling::Arrangement(arrangement)) => {
                    summary.not_copied.push(NotCopied::Arrangement {
                        item: old.id(),
                        arrangement,
                    });
                }
                Some(Filling::Reading { .. }) => {
                    summary.not_copied.push(NotCopied::Reading(old.id()));
                }
                None => {}
            }
        }
        summary.unfinished = sections
            .sections()
            .iter()
            .flat_map(|section| section.items())
            .filter(|item| {
                item.is_slot()
                    && item.filling().is_none()
                    && item.inclusion().effective() != Outcome::Omitted
            })
            .map(PlanItem::id)
            .collect();

        Ok(Derivation {
            source: source.id,
            source_revision: source.revision,
            celebration: source.celebration,
            context,
            language,
            details: PlanDetails {
                choir: None,
                presider: source.details.presider.clone(),
                location: source.details.location.clone(),
                notes: None,
                theme: source.details.theme,
                response_header: copy.response_header,
                psalm_header: copy.psalm_header,
            },
            template: TemplateProvenance {
                template: copy.template,
                revision: copy.revision,
            },
            // The appearance has no language; the plan's own title does.
            title_cue: TitleCue {
                appearance: source.title_cue.appearance.clone(),
                ..TitleCue::default()
            },
            sections,
            bindings,
            summary,
        })
    }

    /// Creates the plan a [`Derivation`] described, refused when the source, or
    /// what rules know of its Celebration, has changed since.
    pub fn create_derived(
        &mut self,
        derivation: &Derivation,
        new: NewPlan,
    ) -> Result<&MassPlan, MassPlanError> {
        let revision = self.plan(derivation.source)?.revision;
        let context = self.celebration(derivation.celebration)?.context();
        if revision != derivation.source_revision || context != derivation.context {
            return Err(MassPlanError::StaleDerivation);
        }
        self.check_new(derivation.celebration, &new)?;
        let mut details = derivation.details.clone();
        new.apply(&mut details);
        self.insert(MassPlan {
            id: new.id,
            revision: new.revision,
            celebration: derivation.celebration,
            schedule: new.schedule,
            language: derivation.language,
            details,
            template: Some(derivation.template),
            title_cue: derivation.title_cue.clone(),
            sections: derivation.sections.clone(),
            bindings: derivation.bindings.clone(),
            archive: ArchiveState::Active,
        })
    }
}

/// Whether a source item's place is taken by a target item.
fn counterparts(source: &TemplateItemKind, target: &TemplateItemKind) -> bool {
    match (source, target) {
        (TemplateItemKind::SongSlot { moment }, TemplateItemKind::SongSlot { moment: other }) => {
            match_key(moment) == match_key(other)
        }
        _ => source == target,
    }
}
