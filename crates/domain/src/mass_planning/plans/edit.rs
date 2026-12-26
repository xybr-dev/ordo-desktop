//! The named operations that change one plan, each as a new revision.

use std::collections::BTreeSet;

use crate::identity::{MassItemId, MassPlanId, RevisionId, ThemeId};
use crate::mass_planning::items::PlanItem;
use crate::mass_planning::plans::error::{MassPlanError, PlanRecord};
use crate::mass_planning::plans::findings::new_result;
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::links::{EntryRevisions, bind};
use crate::mass_planning::plans::model::{
    MassPlan, PlanDetails, Schedule, TitleAppearance, TitleCue,
};
use crate::mass_planning::templates::{CelebrationContext, Evaluation, Inclusion, Override};
use crate::mass_planning::theme_resolution::ThemeOwner;
use crate::mass_sections::{MassSections, SectionError};
use crate::projected_header::HeaderChoice;
use crate::song_library::{Language, canonical};

impl MassPlans {
    /// Moves a plan to another allowed day or time.
    pub fn reschedule(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        schedule: Schedule,
    ) -> Result<(), MassPlanError> {
        let celebration = self.plan(id)?.celebration;
        let date = self.celebration(celebration)?.details.date;
        self.change(id, revision, |plan| {
            schedule.check(date).map_err(MassPlanError::Schedule)?;
            plan.schedule = schedule;
            Ok(())
        })
    }

    /// Replaces the Choir, Presider, location, notes, Theme and headers.
    pub fn edit_details(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        details: PlanDetails,
    ) -> Result<(), MassPlanError> {
        self.change(id, revision, |plan| {
            details.check()?;
            plan.details = details;
            Ok(())
        })
    }

    /// Changes the primary language to another of Ordo's list. What was written
    /// for Readings and the Responsorial Psalm needs review, because it must be
    /// in the plan's language (Decision 80). All content, the headers and the
    /// template it came from stay. The language it already has makes no
    /// revision.
    pub fn change_language(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        language: &str,
    ) -> Result<(), MassPlanError> {
        let current = self.check_edit(id, revision)?.language;
        let Some(language) = canonical(language).map(Language::name) else {
            return Err(MassPlanError::UnlistedLanguage(language.to_owned()));
        };
        if language == current {
            return Ok(());
        }
        self.change(id, revision, |plan| {
            plan.language = language;
            let written: Vec<_> = plan
                .items()
                .filter(|item| item.content().is_written_reading())
                .map(PlanItem::id)
                .collect();
            for item in written {
                update_item(plan, item, |item| {
                    item.set_needs_review(true);
                    Ok(())
                })?;
            }
            Ok(())
        })
    }

    /// Sets the Mass Theme, or none for the parish default, and removes the
    /// overrides of the owners in `inherit`, as one revision (Decision 95). Every
    /// other override stays. Refused when one of them has no override. The Mass
    /// Theme it already has, with none to remove, makes no revision.
    pub fn set_mass_theme(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        theme: Option<ThemeId>,
        inherit: &[ThemeOwner],
    ) -> Result<(), MassPlanError> {
        if self.check_edit(id, revision)?.details.theme == theme && inherit.is_empty() {
            return Ok(());
        }
        self.change(id, revision, |plan| {
            plan.details.theme = theme;
            for owner in inherit {
                let none = MassPlanError::NoThemeOverride(*owner);
                match owner {
                    ThemeOwner::TitleCue => {
                        let TitleAppearance::Theme(_) = plan.title_cue.appearance else {
                            return Err(none);
                        };
                        plan.title_cue.appearance = TitleAppearance::Inherit;
                    }
                    ThemeOwner::Item(item) => update_item(plan, *item, |item| {
                        item.theme().ok_or(none)?;
                        item.set_theme(None);
                        Ok(())
                    })?,
                }
            }
            Ok(())
        })
    }

    /// Replaces the title Cue's settings.
    pub fn set_title_cue(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        cue: TitleCue,
    ) -> Result<(), MassPlanError> {
        self.change(id, revision, |plan| {
            cue.check()?;
            plan.title_cue = cue;
            Ok(())
        })
    }

    /// Sets or clears an item's Theme override.
    pub fn set_item_theme(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        theme: Option<ThemeId>,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            item.set_theme(theme);
            Ok(())
        })
    }

    /// Chooses the header a response or Psalm projects.
    pub fn set_header_choice(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        header: HeaderChoice,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| item.set_header(header))
    }

    /// Sets or clears the operator's Include or Omit choice.
    pub fn set_override(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        operator: Option<Override>,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            let mut inclusion = item.inclusion();
            inclusion.set_override(operator);
            item.set_inclusion(inclusion);
            Ok(())
        })
    }

    /// Changes sections and items as one new revision. When `edit` fails, none
    /// of its changes are kept. An item that stays keeps its review mark, its
    /// title and what it holds; the named operations change those. An entry
    /// linked for the first time is bound to its revision in `latest`.
    ///
    /// Undo does not repeat a section edit. It saves the plan's earlier content
    /// back.
    pub fn edit_sections(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        latest: &EntryRevisions,
        edit: impl FnOnce(&mut MassSections<PlanItem>) -> Result<(), SectionError>,
    ) -> Result<(), MassPlanError> {
        let before = self.check_edit(id, revision)?;
        let mut plan = before.clone();
        edit(&mut plan.sections).map_err(MassPlanError::Section)?;
        for item in plan.items() {
            let Some(old) = before.sections.item(item.id()) else {
                continue;
            };
            if old.needs_review() != item.needs_review() {
                return Err(MassPlanError::ReviewMarkChanged(item.id()));
            }
            item.check_unchanged(old)?;
        }
        plan.bindings = bind(&plan.bindings, &plan.sections, latest)?;
        self.check_identities(id, &plan.sections)?;
        self.reserve_identities(id, &plan.sections);
        plan.revision = revision;
        self.plans.insert(id, plan);
        Ok(())
    }

    /// Clears one item's review mark.
    pub fn clear_review(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            if !item.needs_review() {
                return Err(MassPlanError::NotMarked(item.id()));
            }
            item.set_needs_review(false);
            Ok(())
        })
    }

    /// Marks an item for review. A Liturgy import uses it where words of an
    /// earlier occasion stay beside new ones.
    pub(in crate::mass_planning) fn mark_for_review(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
    ) -> Result<(), MassPlanError> {
        self.change_item(id, revision, item, |item| {
            item.set_needs_review(true);
            Ok(())
        })
    }

    /// Clears the review marks of all Readings, refused when none is marked or
    /// when `shown` no longer names exactly the marked ones.
    pub fn clear_reading_reviews(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        shown: &[MassItemId],
    ) -> Result<(), MassPlanError> {
        self.change(id, revision, |plan| {
            let marked = plan.readings_needing_review();
            if marked.is_empty() {
                return Err(MassPlanError::NoMarkedReading);
            }
            let shown: BTreeSet<_> = shown.iter().copied().collect();
            if shown != marked.iter().copied().collect() {
                return Err(MassPlanError::StaleReviewList);
            }
            for item in marked {
                update_item(plan, item, |item| {
                    item.set_needs_review(false);
                    Ok(())
                })?;
            }
            Ok(())
        })
    }

    /// Takes the rule's new result for one item; an override stays.
    pub fn accept_rule_result(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
    ) -> Result<(), MassPlanError> {
        let context = self.context_of(id)?;
        self.change_item(id, revision, item, |item| {
            let now = new_result(item, context).ok_or(MassPlanError::NoNewResult)?;
            accept(item, now);
            Ok(())
        })
    }

    /// Takes every new rule result of a plan.
    pub fn accept_rule_results(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
    ) -> Result<(), MassPlanError> {
        let context = self.context_of(id)?;
        self.change(id, revision, |plan| {
            let turned: Vec<_> = plan
                .items()
                .filter_map(|item| Some((item.id(), new_result(item, context)?)))
                .collect();
            if turned.is_empty() {
                return Err(MassPlanError::NoNewResult);
            }
            for (item, now) in turned {
                update_item(plan, item, |item| {
                    accept(item, now);
                    Ok(())
                })?;
            }
            Ok(())
        })
    }

    fn context_of(&self, id: MassPlanId) -> Result<CelebrationContext, MassPlanError> {
        let celebration = self.plan(id)?.celebration;
        Ok(self.celebration(celebration)?.context())
    }

    /// The plan, when it may be edited as `revision`.
    pub(super) fn check_edit(
        &self,
        id: MassPlanId,
        revision: RevisionId,
    ) -> Result<&MassPlan, MassPlanError> {
        let plan = self.plan(id)?;
        self.check_celebration_active(plan.celebration)?;
        if plan.archive.is_archived() {
            let record = PlanRecord::Plan(id);
            return Err(MassPlanError::Archived(record));
        }
        if plan.revision == revision {
            return Err(MassPlanError::RevisionUnchanged);
        }
        Ok(plan)
    }

    /// Applies an edit to a copy of the plan and keeps it only on success.
    pub(super) fn change(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        edit: impl FnOnce(&mut MassPlan) -> Result<(), MassPlanError>,
    ) -> Result<(), MassPlanError> {
        let mut plan = self.check_edit(id, revision)?.clone();
        edit(&mut plan)?;
        plan.revision = revision;
        self.plans.insert(id, plan);
        Ok(())
    }

    pub(super) fn change_item(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        edit: impl FnOnce(&mut PlanItem) -> Result<(), MassPlanError>,
    ) -> Result<(), MassPlanError> {
        self.change(id, revision, |plan| update_item(plan, item, edit))
    }
}

pub(super) fn update_item(
    plan: &mut MassPlan,
    id: MassItemId,
    edit: impl FnOnce(&mut PlanItem) -> Result<(), MassPlanError>,
) -> Result<(), MassPlanError> {
    let mut item = plan
        .sections
        .item(id)
        .ok_or(MassPlanError::UnknownItem(id))?
        .clone();
    edit(&mut item)?;
    plan.sections
        .replace_item(item)
        .map_err(MassPlanError::Section)
}

fn accept(item: &mut PlanItem, now: Evaluation) {
    let mut inclusion = Inclusion::new(now);
    inclusion.set_override(item.inclusion().operator());
    item.set_inclusion(inclusion);
}
