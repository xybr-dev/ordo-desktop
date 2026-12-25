//! What every History does the same way: opening its slideover, reading off
//! the GPUI thread, confirming a restore, restoring and undoing.

use std::rc::Rc;

use domain::identity::RevisionId;
use gpui::{App, Context, Entity, SharedString, Task, Window};
use ui::overlay::{Overlay, OverlayHost, Toast, TwoStage};

use super::{
    AfterRestore, BACK, COULDNT_OPEN, COULDNT_SAVE, KEEP, Load, Presenting, TITLE, UNDO_BLOCKED,
    list::HistoryList, model::SessionRow, time,
};
use crate::edit_session::NavigationGuard;

/// Restores a revision over the expected head and answers with the new head.
/// The flag says the write is an Undo.
pub(crate) type Write =
    Rc<dyn Fn(RevisionId, RevisionId, bool, &mut App) -> Task<Result<RevisionId, SharedString>>>;

/// How one entity is restored.
pub(crate) struct Restorer<T> {
    /// What the hook is told it is of.
    pub of: T,
    pub write: Write,
    pub after: AfterRestore<T>,
}

/// The overlay surfaces of one History and the work in flight for them.
pub(crate) struct Surfaces {
    pub host: OverlayHost,
    history_id: usize,
    compare_id: Option<usize>,
    task: Option<Task<()>>,
    restoring: bool,
    dismissed: bool,
}

impl Surfaces {
    pub(crate) fn new(host: OverlayHost) -> Self {
        Self {
            host,
            history_id: 0,
            compare_id: None,
            task: None,
            restoring: false,
            dismissed: false,
        }
    }
}

/// A History that compares a revision and restores it.
pub(crate) trait RestorableHistory: HistoryList {
    /// What the after-restore hook is told it is of.
    type Of: Copy + 'static;
    /// What the store answers with.
    type Read: Send + 'static;

    fn surfaces(&mut self) -> &mut Surfaces;

    /// The open comparison's footer.
    fn stage(&mut self) -> &mut Option<TwoStage>;

    fn restorer(&self) -> Restorer<Self::Of>;

    /// Takes the answer of the read.
    fn loaded(&mut self, read: Result<(Self::Read, Vec<SessionRow>), SharedString>);

    /// The comparison closed.
    fn comparison_closed(&mut self) {}
}

/// Opens the History slideover of `view` on the shell's overlay layer.
pub(crate) fn open<V: RestorableHistory>(
    view: &Entity<V>,
    description: String,
    footnote: &'static str,
    window: &mut Window,
    cx: &mut App,
) {
    let host = view.update(cx, |view, _| view.surfaces().host.clone());
    let body = view.clone();
    let close = view.clone();
    let overlay = Overlay::slideover(TITLE)
        .description(description)
        .body(move |environment, window, cx| {
            body.update(cx, |view, cx| {
                view.render_list(footnote, environment, window, cx)
            })
        })
        .on_close(move |_, cx| {
            close.update(cx, |view, _| view.surfaces().dismissed = true);
        });
    let id = host.open(overlay, window, cx);
    view.update(cx, |view, _| view.surfaces().history_id = id);
}

/// Waits for the read and builds its rows off the GPUI thread. An answer for a
/// closed slideover is dropped.
pub(crate) fn load<V: RestorableHistory>(
    view: &Entity<V>,
    read: Task<Result<V::Read, SharedString>>,
    rows: fn(&V::Read, ::time::OffsetDateTime, ::time::UtcOffset) -> Vec<SessionRow>,
    window: &mut Window,
    cx: &mut App,
) {
    let weak = view.downgrade();
    let task = window.spawn(cx, async move |cx| {
        let built = match read.await {
            Ok(read) => {
                let now = ::time::OffsetDateTime::now_utc();
                let offset = time::local_offset();
                Ok(cx
                    .background_executor()
                    .spawn(async move {
                        let rows = rows(&read, now, offset);
                        (read, rows)
                    })
                    .await)
            }
            Err(message) if message.is_empty() => Err(COULDNT_OPEN.into()),
            Err(message) => Err(message),
        };
        cx.update(|window, cx| {
            let _ = weak.update(cx, |view, cx| {
                if view.surfaces().dismissed {
                    return;
                }
                view.loaded(built);
                let depth = view.surfaces().host.depth(cx);
                // The list takes focus only once it is drawn: a refusal or a
                // loading line has no key handler, and focus on the list's
                // handle would leave Escape with nothing to dispatch from.
                let presenting = cx.has_global::<Presenting>();
                let parts = view.parts();
                if matches!(parts.load, Load::Ready) && depth == 1 && !presenting {
                    parts.focus.focus(window, cx);
                }
                cx.notify();
            });
        })
        .ok();
    });
    view.update(cx, |view, _| view.surfaces().task = Some(task));
}

/// The words of a comparison's footer and of its confirmation.
pub(crate) struct Question {
    pub footer: String,
    pub restore: &'static str,
    pub title: String,
    pub message: String,
    pub confirm: String,
}

/// The revision a confirmation restores, and the head it restores over.
#[derive(Clone)]
pub(crate) struct Chosen {
    pub revision: RevisionId,
    pub head: RevisionId,
    /// Whether the head can be read, so that Undo can bring it back.
    pub undoable: bool,
    /// When the revision was made, in words.
    pub at: String,
}

/// The footer that asks before restoring. `offered` is false where there is
/// nothing to restore. `confirmed` is told what was confirmed; most Histories
/// pass [`restore_chosen`].
pub(crate) fn confirmation<V: RestorableHistory>(
    question: Question,
    chosen: Chosen,
    offered: bool,
    confirmed: fn(&mut V, Chosen, &mut Window, &mut Context<V>),
    cx: &mut Context<V>,
) -> TwoStage {
    let weak = cx.weak_entity();
    let stage = TwoStage::new(question.footer, BACK, question.restore, cx).confirmation(
        question.title,
        question.message,
        KEEP,
        question.confirm,
        move |window, cx| {
            let chosen = chosen.clone();
            let _ = weak.update(cx, |view, cx| confirmed(view, chosen, window, cx));
        },
    );
    if offered { stage } else { stage.without_ask() }
}

/// Restores what was confirmed, through the open comparison's footer.
pub(crate) fn restore_chosen<V: RestorableHistory>(
    view: &mut V,
    chosen: Chosen,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    if let Some(stage) = view.stage().clone() {
        restore(view, chosen, stage, window, cx);
    }
}

/// Opens `overlay` as the comparison nested in History.
pub(crate) fn show_comparison<V: RestorableHistory>(
    view: &mut V,
    overlay: Overlay,
    stage: TwoStage,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    *view.stage() = Some(stage.clone());
    let closed = cx.weak_entity();
    let overlay = overlay
        .on_close(move |_, cx| {
            let _ = closed.update(cx, |view, cx| {
                *view.stage() = None;
                view.surfaces().compare_id = None;
                view.comparison_closed();
                cx.notify();
            });
        })
        .two_stage(stage);
    let host = view.surfaces().host.clone();
    let id = host.open(overlay, window, cx);
    view.surfaces().compare_id = Some(id);
    cx.notify();
}

fn said(message: SharedString) -> SharedString {
    if message.is_empty() {
        COULDNT_SAVE.into()
    } else {
        message
    }
}

/// Restores what was chosen. On success both surfaces close and the toast
/// offers Undo; a refusal stays in the footer and writes nothing.
pub(crate) fn restore<V: RestorableHistory>(
    view: &mut V,
    chosen: Chosen,
    stage: TwoStage,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    if view.surfaces().restoring {
        return;
    }
    view.surfaces().restoring = true;
    let Restorer { of, write, after } = view.restorer();
    let noun = view.parts().noun;
    (after.submitting)(cx);
    let task = write(chosen.revision, chosen.head, false, cx);
    // Held here: History can be closed, and the view dropped, before the write
    // is answered.
    let surfaces = view.surfaces();
    let ids: Vec<usize> = surfaces
        .compare_id
        .into_iter()
        .chain([surfaces.history_id])
        .collect();
    let host = surfaces.host.clone();
    let weak = cx.weak_entity();
    // Detached for the same reason: the store commits the write either way,
    // and the screen underneath has to hear of it.
    window
        .spawn(cx, async move |cx| {
            let outcome = task.await;
            cx.update(|window, cx| {
                let view = weak.upgrade();
                let dismissed = view.as_ref().is_none_or(|view| {
                    view.update(cx, |view, _| {
                        view.surfaces().restoring = false;
                        view.surfaces().dismissed
                    })
                });
                let new_head = match outcome {
                    Ok(new_head) => new_head,
                    Err(message) if dismissed => {
                        host.notify(Toast::failure(said(message)), cx);
                        return;
                    }
                    Err(message) => {
                        stage.set_refusal(Some(said(message)), cx);
                        return;
                    }
                };
                // Closing the surfaces runs their dismiss hooks, which update
                // the view, so this is outside any update of it.
                for id in ids {
                    host.close(id, window, cx);
                }
                // The screen is refreshed first: what it could show decides
                // what is said.
                if let Some(instead) = after.run(of, new_head, window, cx) {
                    host.notify(Toast::failure(instead), cx);
                    return;
                }
                let toast = Toast::confirmation(format!(
                    "Restored the {noun} from {}. Every earlier {noun} is still in History.",
                    chosen.at
                ));
                let toast = if chosen.undoable {
                    let undo = Undo {
                        of,
                        write,
                        after,
                        host: host.clone(),
                        previous: chosen.head,
                        new_head,
                    };
                    toast.undo("Undo", move |window, cx| undo.clone().run(window, cx))
                } else {
                    toast
                };
                host.notify(toast, cx);
            })
            .ok();
        })
        .detach();
}

/// The toast's **Undo**: the previous head restored over the new one.
#[derive(Clone)]
struct Undo<T> {
    of: T,
    write: Write,
    after: AfterRestore<T>,
    host: OverlayHost,
    previous: RevisionId,
    new_head: RevisionId,
}

impl<T: Copy + 'static> Undo<T> {
    /// Settles pending edits first, so that Undo never overwrites them.
    fn run(self, window: &mut Window, cx: &mut App) {
        let flush = (self.after.flush)(window, cx);
        // The store queue owns the one-shot write once it is sent, so the task
        // is detached: dropping it must not cancel an Undo that began.
        window
            .spawn(cx, async move |cx| {
                if flush.await == NavigationGuard::Blocked {
                    cx.update(|_, cx| self.host.notify(Toast::failure(UNDO_BLOCKED), cx))
                        .ok();
                    return;
                }
                let sent = cx.update(|_, cx| {
                    (self.after.submitting)(cx);
                    (self.write)(self.previous, self.new_head, true, cx)
                });
                let Ok(task) = sent else { return };
                let outcome = task.await;
                cx.update(|window, cx| match outcome {
                    Ok(head) => {
                        if let Some(instead) = self.after.run(self.of, head, window, cx) {
                            self.host.notify(Toast::failure(instead), cx);
                        }
                    }
                    Err(message) => self.host.notify(Toast::failure(said(message)), cx),
                })
                .ok();
            })
            .detach();
    }
}
