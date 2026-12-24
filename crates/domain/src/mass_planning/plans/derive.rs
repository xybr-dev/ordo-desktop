//! Duplicate for another Mass in another language (Decision 81): the structure
//! comes from a template in that language, and only compatible Songs cross.

use crate::identity::{
    ArrangementId, CelebrationId, EntityId, MassItemId, MassPlanId, RevisionId, ThemeId,
};
use crate::mass_planning::items::{ChosenSong, EntrySource, Identification, ItemContent, PlanItem};
use crate::mass_planning::plans::create::plan_sections;
use crate::mass_planning::plans::error::MassPlanError;
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::links::{EntryRevisions, bind};
use crate::mass_planning::plans::model::{
    MassPlan, NewPlan, PlanDetails, TemplateProvenance, TitleCue,
};
use crate::mass_planning::templates::{
    CelebrationContext, InstantiateError, MassTemplate, Outcome,
};
use crate::mass_sections::MassSections;
use crate::projected_header::HeaderChoice;
use crate::song_library::{ArchiveState, match_key};

/// Something of the source that the derived plan will not have. Item
/// identities are the source's. A response or prayer from the Library is listed
/// only for its changes for one Mass, since the target template supplies its
/// own (Decision 81).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotCopied {
    /// The private notes.
    Notes,
    /// That the title Cue was turned off. The new plan's is enabled.
    TitleTurnedOff,
    /// The title Cue's own title.
    TitleText,
    /// An item's Theme, header or inclusion choice, its identification Cue or
    /// delivery context, or its changes for one Mass, a Song copy among them.
    Overrides(MassItemId),
    /// An item with no counterpart. A Hold, Blackout, Custom sequence or
    /// content without a Library entry never has one.
    Item(MassItemId),
    /// A Song whose Arrangement is not sung in the target language.
    Arrangement {
        /// The source item.
        item: MassItemId,
        /// Its Arrangement.
        arrangement: ArrangementId,
    },
    /// What was written for a Reading or the Responsorial Psalm.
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
    /// counterpart when the template holds the same slot role, Arrangement or
    /// Library entry.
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
            if let ItemContent::Response { source, .. } = old.content() {
                // The template's own takes its place; what was written for this
                // Mass stays behind.
                match source {
                    EntrySource::Changed { .. } => {
                        summary.not_copied.push(NotCopied::Overrides(old.id()));
                    }
                    EntrySource::Own(_) => summary.not_copied.push(NotCopied::Item(old.id())),
                    EntrySource::Linked(_) | EntrySource::Unset => {}
                }
                continue;
            }
            let Some(position) = open
                .iter()
                .position(|new| counterparts(old.content(), new.content()))
            else {
                summary.not_copied.push(NotCopied::Item(old.id()));
                continue;
            };
            let mut new = open.remove(position);
            if has_overrides(old) {
                summary.not_copied.push(NotCopied::Overrides(old.id()));
            }
            match (old.content(), new.content()) {
                (ItemContent::Song(from), ItemContent::Song(to)) if to.song.is_none() => {
                    let Some(ChosenSong { arrangement, .. }) = from.song else {
                        continue;
                    };
                    if holds_language(arrangement, language) {
                        summary.kept_arrangements.push((new.id(), arrangement));
                        let mut kept = to.clone();
                        kept.song = Some(ChosenSong {
                            arrangement,
                            copy: None,
                        });
                        new.set_content(ItemContent::Song(kept))?;
                        sections.replace_item(new).map_err(MassPlanError::Section)?;
                    } else {
                        summary.not_copied.push(NotCopied::Arrangement {
                            item: old.id(),
                            arrangement,
                        });
                    }
                }
                (ItemContent::Reading { reading, .. }, _) if reading.is_authored() => {
                    summary.not_copied.push(NotCopied::Reading(old.id()));
                }
                (ItemContent::Psalm { psalm, .. }, _) if psalm.is_authored() => {
                    summary.not_copied.push(NotCopied::Reading(old.id()));
                }
                _ => {}
            }
        }
        summary.unfinished = sections
            .sections()
            .iter()
            .flat_map(|section| section.items())
            .filter(|item| {
                item.content().is_empty() && item.inclusion().effective() != Outcome::Omitted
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

/// Whether an item was changed in a way its counterpart does not take over.
fn has_overrides(item: &PlanItem) -> bool {
    let changed = match item.content() {
        ItemContent::Song(content) => {
            content.copy().is_some() || content.identification != Identification::default()
        }
        ItemContent::GeneralPresentation { context, .. } => {
            context.is_some() || item.local().is_some()
        }
        _ => false,
    };
    changed
        || item.theme().is_some()
        || item.inclusion().operator().is_some()
        || item
            .header()
            .is_some_and(|header| *header != HeaderChoice::Inherit)
}

/// Whether a source item's place is taken by a target item.
fn counterparts(source: &ItemContent, target: &ItemContent) -> bool {
    match (source, target) {
        (ItemContent::Song(source), ItemContent::Song(target)) => {
            match (&source.moment, &target.moment) {
                (Some(moment), Some(other)) => match_key(moment) == match_key(other),
                (None, None) => match (&source.song, &target.song) {
                    (Some(song), Some(other)) => song.arrangement == other.arrangement,
                    _ => false,
                },
                _ => false,
            }
        }
        (
            ItemContent::Reading {
                role: Some(role), ..
            },
            ItemContent::Reading { role: other, .. },
        ) => Some(*role) == *other,
        (ItemContent::Psalm { .. }, ItemContent::Psalm { .. }) => true,
        (
            ItemContent::GeneralPresentation { source, .. },
            ItemContent::GeneralPresentation { source: other, .. },
        ) => source.entry().is_some() && source.entry() == other.entry(),
        _ => false,
    }
}
