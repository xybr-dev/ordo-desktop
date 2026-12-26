//! Ctrl+Z over the last change to the Celebration made from the page of one of
//! its Masses (Decision 82).
//!
//! The change is taken back as a new revision with the fields as they were. It
//! is offered only while it is the latest change of the visit and nobody has
//! changed the Celebration since; storage has the last word on that.

use domain::{
    identity::{CelebrationId, HistorySessionId, RevisionId},
    mass_planning::CelebrationDetails,
};
use gpui::{App, Context, Task, WeakEntity};
use ui::overlay::Toast;

use super::Planner;
use crate::{
    masses::{editing::StructureEditor as _, index::store::refusal},
    songs::store::fresh_entity,
};

/// One saved change to the Celebration.
struct SharedChange {
    celebration: CelebrationId,
    /// The revision that saved it.
    revision: RevisionId,
    before: CelebrationDetails,
    /// How many changes the visit had made to the Mass by then.
    changes: u64,
}

/// What Ctrl+Z can take back of the Celebration.
#[derive(Default)]
pub(in crate::masses) struct SharedUndo {
    last: Option<SharedChange>,
    /// It is being taken back. The planner holds it; the write itself goes on
    /// without it.
    undoing: Option<Task<()>>,
}

/// Ctrl+Z and redo for `planner`, the Celebration's last change included.
pub(in crate::masses) fn back_steps(planner: WeakEntity<Planner>) -> impl Fn(bool, &mut App) {
    move |undo, cx| {
        let _ = planner.update(cx, |planner, cx| planner.step_back(undo, cx));
    }
}

impl Planner {
    /// Remembers what `revision` changed in the Celebration of this Mass.
    pub(in crate::masses) fn keep_shared_change(
        &mut self,
        celebration: CelebrationId,
        revision: RevisionId,
        before: CelebrationDetails,
        cx: &mut Context<Self>,
    ) {
        self.shared_change.last = Some(SharedChange {
            celebration,
            revision,
            before,
            changes: self.change_count(cx),
        });
        cx.notify();
    }

    /// Whether Ctrl+Z takes back a change to the Celebration now.
    pub(in crate::masses) fn undoes_shared(&self, cx: &App) -> bool {
        self.shared_change.last.as_ref().is_some_and(|last| {
            let plans = &self.store().read(cx).records().plans;
            let own = plans.plan(self.plan()).map(|plan| plan.celebration());
            let current = plans.celebration(last.celebration);
            own == Ok(last.celebration)
                && current.is_ok_and(|current| current.revision() == last.revision)
                && last.changes == self.change_count(cx)
        })
    }

    /// Ctrl+Z, or redo, of the latest change, whether it was made to the Mass
    /// or to its Celebration.
    pub(in crate::masses) fn step_back(&mut self, undo: bool, cx: &mut Context<Self>) {
        // A key held down must not go on to the Mass meanwhile.
        if self.shared_change.undoing.is_some() {
            return;
        }
        if !undo || !self.undoes_shared(cx) {
            self.step(undo, cx);
            return;
        }
        let Some(last) = self.shared_change.last.take() else {
            return;
        };
        let (id, parent, before) = (last.celebration, last.revision, last.before.clone());
        let session = HistorySessionId::from_entity(fresh_entity());
        let saved = self.store().clone().update(cx, |store, cx| {
            store.submit(
                move |source| async move {
                    let saved = source.save_celebration(id, before, session, parent).await;
                    saved.map(|_| ()).map_err(refusal)
                },
                cx,
            )
        });
        self.shared_change.undoing = Some(cx.spawn(async move |planner, cx| {
            let outcome = saved.await;
            let _ = planner.update(cx, |planner, cx| {
                planner.shared_change.undoing = None;
                let title = last.before.title.clone();
                let toast = match outcome {
                    Ok(()) => Toast::confirmation(format!("Took back the change to {title}.")),
                    Err(why) => {
                        // It can be tried again while nobody has changed it.
                        planner.shared_change.last = Some(last);
                        Toast::failure(format!(
                            "The change to {title} wasn\u{2019}t taken back. {why}"
                        ))
                    }
                };
                planner.overlays().clone().notify(toast, cx);
                cx.notify();
            });
        }));
    }
}
