//! The leave guard of a page over a [`StructureEditor`]: what is pending is
//! written first, and a save that fails asks before anything is lost. A newer
//! request replaces one still waiting.

use std::rc::Rc;

use gpui::{App, Context, Entity, Task, Window};
use ui::{overlay::Overlay, primitives::Availability};

use super::editing::StructureEditor;
use crate::{
    edit_session::NavigationGuard,
    shell::{SAVE_GUARD_DESCRIPTION, SAVE_GUARD_TITLE},
};

/// What runs once the editor has been left.
pub(crate) type Then = Rc<dyn Fn(&mut Window, &mut App)>;

/// A page that can hold an editor. It says how a visit ends; the provided
/// methods guard the way there.
pub(crate) trait LeaveGuard: Sized + 'static {
    type Editor: StructureEditor;

    fn open_editor(&self) -> Option<Entity<Self::Editor>>;
    /// The save a way out is waiting on.
    fn departing(&mut self) -> &mut Option<Task<()>>;
    /// Closes what the visit has up and ends it. `discard` drops what could
    /// not be saved.
    fn end_visit(
        &mut self,
        editor: &Entity<Self::Editor>,
        discard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    );

    /// Drops a way out that is still waiting on a save, as when the Presenter
    /// takes the window: its question would open over it.
    fn give_up_leaving(&mut self) {
        *self.departing() = None;
    }

    /// Leaves the editor and runs `then`. A failed save asks, unless `quiet`,
    /// where the operator's choice to go stands (nothing may cover the
    /// Presenter).
    fn leave_then(&mut self, then: Then, quiet: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.open_editor() else {
            window.defer(cx, move |window, cx| then(window, cx));
            return;
        };
        let flush = editor.update(cx, |editor, cx| editor.request_navigation(cx));
        *self.departing() = Some(cx.spawn_in(window, async move |this, cx| {
            let guard = flush.await;
            let _ = this.update_in(cx, |this, window, cx| {
                *this.departing() = None;
                let blocked = guard == NavigationGuard::Blocked;
                if blocked && !quiet {
                    this.ask_to_leave(then, window, cx);
                    return;
                }
                if blocked {
                    let named = <Self::Editor as StructureEditor>::WORDS.named;
                    eprintln!("ordo: {named} could not be saved before leaving");
                }
                this.end_visit(&editor, blocked, window, cx);
                // `then` may read this page.
                window.defer(cx, move |window, cx| then(window, cx));
            });
        }));
    }

    /// The dialog a failed save opens on the way out. After a conflict a retry
    /// could only fail again, so it is not offered.
    fn ask_to_leave(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.open_editor() else {
            return;
        };
        // A second way out while the question is up waits for its answer.
        let overlays = editor.read(cx).overlays().clone();
        if overlays.top(cx).as_deref() == Some(SAVE_GUARD_TITLE) {
            return;
        }
        let conflicted = editor.read(cx).is_conflicted();
        let weak = cx.weak_entity();
        let retry = {
            let (weak, then, editor) = (weak.clone(), then.clone(), editor.clone());
            move |window: &mut Window, cx: &mut App| {
                editor.update(cx, |editor, cx| editor.retry_save(cx));
                let then = then.clone();
                let _ = weak.update(cx, |this, cx| this.leave_then(then, false, window, cx));
            }
        };
        let host = overlays.clone();
        let leave = move |window: &mut Window, cx: &mut App| {
            host.close_top(window, cx);
            let _ = weak.update(cx, |this, cx| this.end_visit(&editor, true, window, cx));
            let then = then.clone();
            window.defer(cx, move |window, cx| then(window, cx));
        };
        let dialog = Overlay::dialog(SAVE_GUARD_TITLE);
        let dialog = if conflicted {
            dialog
                .description(<Self::Editor as StructureEditor>::WORDS.leaving_loses)
                .primary("Keep editing", |_, _| {})
        } else {
            dialog
                .description(SAVE_GUARD_DESCRIPTION)
                .primary("Retry save", retry)
                .secondary("Keep editing", |_, _| {})
        };
        let dialog =
            dialog.leading_gated("Leave without saving", |_| Availability::Available, leave);
        overlays.open(dialog, window, cx);
        cx.notify();
    }
}
