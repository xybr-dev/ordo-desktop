//! Ctrl+Z over the last change to the Celebration made from the page of one of
//! its Masses (Decision 82).
//!
//! The change is taken back as a new revision with the fields as they were. It
//! is offered only while it is the latest change of the visit and nobody has
//! changed the Celebration since; storage has the last word on that.

use domain::{
    identity::{CelebrationId, RevisionId},
    mass_planning::CelebrationDetails,
};
use gpui::{App, Context, EventEmitter, WeakEntity};

use super::Planner;
use crate::masses::editing::StructureEditor as _;

/// One saved change to the Celebration.
#[derive(Clone)]
pub(in crate::masses) struct SharedChange {
    pub celebration: CelebrationId,
    /// The revision that saved it.
    pub revision: RevisionId,
    pub before: CelebrationDetails,
    /// How many changes the visit had made to the Mass by then.
    changes: u64,
}

/// What Ctrl+Z can take back of the Celebration.
#[derive(Default)]
pub(in crate::masses) struct SharedUndo {
    last: Option<SharedChange>,
    /// It is being taken back.
    undoing: bool,
}

/// Asks the page's owner to take a change back, which outlives the page.
pub(in crate::masses) struct UndoShared(pub SharedChange);

impl EventEmitter<UndoShared> for Planner {}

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
                && current.is_ok_and(|current| {
                    !current.archive_state().is_archived() && current.revision() == last.revision
                })
                && last.changes == self.change_count(cx)
        })
    }

    /// Ctrl+Z, or redo, of the latest change, whether it was made to the Mass
    /// or to its Celebration.
    pub(in crate::masses) fn step_back(&mut self, undo: bool, cx: &mut Context<Self>) {
        // A key held down must not go on to the Mass meanwhile.
        if self.shared_change.undoing {
            return;
        }
        if !undo || !self.undoes_shared(cx) {
            self.step(undo, cx);
            return;
        }
        let Some(last) = self.shared_change.last.take() else {
            return;
        };
        self.shared_change.undoing = true;
        cx.emit(UndoShared(last));
        cx.notify();
    }

    /// The change was taken back, or `refused` gives it back.
    pub(in crate::masses) fn shared_undone(
        &mut self,
        refused: Option<SharedChange>,
        cx: &mut Context<Self>,
    ) {
        self.shared_change.undoing = false;
        if let Some(refused) = refused {
            self.shared_change.last = Some(refused);
            // It can be tried again only while nobody has changed it.
            if !self.undoes_shared(cx) {
                self.shared_change.last = None;
            }
        }
        cx.notify();
    }
}
