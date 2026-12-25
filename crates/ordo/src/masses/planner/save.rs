//! Writing a plan: the edit an outline asks for, tried by the domain's own
//! rules, and the port its [`EditSession`] saves through.
//!
//! [`EditSession`]: crate::edit_session::EditSession

use std::{
    cell::{Cell, RefCell},
    future::Future,
    pin::Pin,
    rc::Rc,
};

use domain::{
    identity::{MassPlanId, RevisionId},
    mass_planning::{
        EntryRevisions, HydrateCelebration, HydratePlan, MassPlans, PlanItem, PlanRecord,
    },
};
use gpui::{AsyncApp, SharedString, WeakEntity};
use storage::{MassPlanContent, StorageError};

use crate::{
    edit_session::{CommitPoint, RevisionPort, SaveFailure},
    mass_structure::Edit,
    masses::index::store::{MassesStore, Records},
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

/// Every revision this visit has read or written, so that a read older than a
/// save is not taken for a change made elsewhere.
pub(super) type Written = Rc<RefCell<Vec<RevisionId>>>;

/// Persists the content through the store, over the revision it last wrote.
pub(super) struct Port {
    pub store: WeakEntity<MassesStore>,
    pub plan: MassPlanId,
    pub base: Rc<Cell<RevisionId>>,
    pub written: Written,
    /// Set when the plan can no longer be written over: a newer revision, or a
    /// plan that was archived or deleted.
    pub conflicted: Rc<Cell<bool>>,
    pub cx: AsyncApp,
}

impl RevisionPort<MassPlanContent> for Port {
    fn commit(
        &self,
        content: MassPlanContent,
        point: CommitPoint,
    ) -> Pin<Box<dyn Future<Output = Result<(), SaveFailure>>>> {
        let (store, plan) = (self.store.clone(), self.plan);
        let (base, written) = (self.base.clone(), self.written.clone());
        let conflicted = self.conflicted.clone();
        let mut cx = self.cx.clone();
        // The store is updated when the future is polled: the session holds
        // its own entity while it calls this.
        Box::pin(async move {
            let failure = |message: &str| SaveFailure {
                message: SharedString::from(message.to_owned()),
            };
            let Some(session) = point.session else {
                return Err(failure("A Mass is saved as edits."));
            };
            let saving = store
                .update(&mut cx, |store, cx| {
                    let records = store.records();
                    let record = PlanRecord::Plan(plan);
                    let active = records
                        .plans
                        .plan(plan)
                        .is_ok_and(|found| !found.archive_state().is_archived())
                        && !records.held(record);
                    active.then(|| store.save_plan(plan, content, session, base.get(), cx))
                })
                .map_err(|_| failure("The parish store is not open."))?;
            let Some(saving) = saving else {
                conflicted.set(true);
                return Err(failure("This Mass can no longer be changed."));
            };
            match saving.await {
                Ok(revision) => {
                    base.set(revision);
                    written.borrow_mut().push(revision);
                    Ok(())
                }
                Err(error) => {
                    eprintln!("a Mass plan was not saved: {error}");
                    if matches!(error, StorageError::StaleRevision { .. }) {
                        conflicted.set(true);
                    }
                    Err(failure("The Mass couldn\u{2019}t be saved."))
                }
            }
        })
    }
}
