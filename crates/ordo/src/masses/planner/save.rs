//! Writing a plan: the edit an outline asks for, tried by the domain's own
//! rules, and how its draft is saved.

use domain::{
    identity::{HistorySessionId, MassPlanId, RevisionId},
    mass_planning::{
        EntryRevisions, HydrateCelebration, HydratePlan, MassPlans, PlanItem, PlanRecord,
    },
};
use gpui::{AsyncApp, WeakEntity};
use storage::MassPlanContent;

use crate::{
    mass_structure::Edit,
    masses::{
        editing::{Refused, Saving},
        index::store::{MassesStore, Records},
    },
    songs::store::fresh_entity,
};

/// `content` after `edit`, or `None` when the domain refuses it. An item that
/// stays keeps its content, review mark and overrides.
pub(super) fn edited(
    records: &Records,
    plan: MassPlanId,
    content: &MassPlanContent,
    edit: Edit<PlanItem>,
) -> Option<MassPlanContent> {
    let stored = records.plans.plan(plan).ok()?;
    let celebration = records.plans.celebration(stored.celebration()).ok()?;
    let working = HydratePlan {
        id: plan,
        revision: stored.revision(),
        celebration: stored.celebration(),
        schedule: content.schedule,
        language: content.language.clone(),
        details: content.details.clone(),
        template: content.template,
        title_cue: content.title_cue.clone(),
        sections: content.sections.clone(),
        bindings: content.bindings.clone(),
        archive_state: stored.archive_state(),
    };
    let celebrations = vec![HydrateCelebration::from(celebration)];
    let mut library = MassPlans::hydrate(celebrations, vec![working], Vec::new()).ok()?;
    let next = RevisionId::from_entity(fresh_entity());
    let done = match edit {
        // A section edit may not change what an item is called.
        Edit::ReplaceItem(item) => {
            library.set_item_title(plan, next, item.id(), item.title().clone())
        }
        edit => library.edit_sections(plan, next, &EntryRevisions::new(), |sections| {
            edit.apply(sections)
        }),
    };
    done.ok()?;
    library.plan(plan).ok().map(MassPlanContent::from)
}

/// Saves the plan through `store`, unless it may no longer be written over.
pub(super) fn saving(
    store: WeakEntity<MassesStore>,
    plan: MassPlanId,
) -> impl Fn(&mut AsyncApp, MassPlanContent, HistorySessionId, RevisionId) -> Result<Saving, Refused>
{
    move |cx, content, session, base| {
        let saving = store
            .update(cx, |store, cx| {
                let records = store.records();
                let record = PlanRecord::Plan(plan);
                let active = records
                    .plans
                    .plan(plan)
                    .is_ok_and(|found| !found.archive_state().is_archived())
                    && !records.held(record);
                active.then(|| store.save_plan(plan, content, session, base, cx))
            })
            .map_err(|_| Refused::Closed)?;
        saving.ok_or(Refused::Unwritable("This Mass can no longer be changed."))
    }
}
