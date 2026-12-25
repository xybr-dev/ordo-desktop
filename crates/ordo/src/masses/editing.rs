//! Editing a structure over an [`EditSession`], for every page that does.
//!
//! [`Draft`] is the working copy of one visit and [`StructureEditor`] what its
//! owner does with it. Each discrete change is one step of Undo, with a toast
//! that takes it back until something else has changed. A failed save blocks
//! further changes, and after a conflict nothing is written over.

use std::{
    cell::{Cell, RefCell},
    future::Future,
    pin::Pin,
    rc::Rc,
};

use domain::{
    identity::{HistorySessionId, RevisionId},
    mass_sections::MassSections,
    revisions::EditPoint,
};
use gpui::{
    App, AppContext as _, AsyncApp, Context, Div, Entity, InteractiveElement, ParentElement as _,
    SharedString, Styled as _, Task, WeakEntity, Window, div, px, rgb,
};
use storage::StorageError;
use ui::{
    environment::UiEnvironment,
    overlay::{OverlayHost, Toast},
    primitives::button::Button,
    tokens,
};

use crate::{
    commands::registry::{EDIT_SESSION_CONTEXT, Redo, Undo},
    edit_session::{
        CommitPoint, EditSession, Edited, NavigationGuard, RevisionPort, SaveFailure, SaveState,
    },
    mass_structure::{Added, Change, Edit},
    three_panes::PaneOwner,
};

const RETRY_FIRST: &str = "Retry the save before changing the outline.";
/// Why a choice in a pane waits for a failed save.
pub(crate) const RETRY_BEFORE_CHOICE: &str = "Retry the save before changing anything else.";
const STILL_SAVING: &str = "Still saving. Try again.";

/// What one kind of structure says about itself.
pub(crate) struct Words {
    /// How the log names it.
    pub named: &'static str,
    pub not_edits: &'static str,
    pub not_saved: &'static str,
    /// Someone else saved first.
    pub changed_elsewhere: &'static str,
    /// The same, to someone about to leave.
    pub leaving_loses: &'static str,
    /// A toast's **Undo** came too late.
    pub changed_since: &'static str,
}

/// Why the store wasn't asked to save.
pub(crate) enum Refused {
    Closed,
    /// The record can no longer be written over.
    Unwritable(&'static str),
}

/// A store's save under way, answering with the new revision.
pub(crate) type Saving = Task<Result<RevisionId, StorageError>>;

/// Asks the owner's store to save content over a revision.
type Save<C> = dyn Fn(&mut AsyncApp, C, HistorySessionId, RevisionId) -> Result<Saving, Refused>;

/// Persists the content through the store, over the revision it last wrote.
struct Port<C> {
    words: &'static Words,
    save: Rc<Save<C>>,
    base: Rc<Cell<RevisionId>>,
    written: Rc<RefCell<Vec<RevisionId>>>,
    conflicted: Rc<Cell<bool>>,
    cx: AsyncApp,
}

impl<C: 'static> RevisionPort<C> for Port<C> {
    fn commit(
        &self,
        content: C,
        point: CommitPoint,
    ) -> Pin<Box<dyn Future<Output = Result<(), SaveFailure>>>> {
        let (words, save) = (self.words, self.save.clone());
        let (base, written) = (self.base.clone(), self.written.clone());
        let conflicted = self.conflicted.clone();
        let mut cx = self.cx.clone();
        // The store is updated when the future is polled: the session holds
        // its own entity while it calls this.
        Box::pin(async move {
            let failure = |message: &'static str| SaveFailure {
                message: SharedString::from(message),
            };
            let Some(session) = point.session else {
                return Err(failure(words.not_edits));
            };
            let saving = match save(&mut cx, content, session, base.get()) {
                Ok(saving) => saving,
                Err(Refused::Closed) => return Err(failure("The parish store is not open.")),
                Err(Refused::Unwritable(why)) => {
                    conflicted.set(true);
                    return Err(failure(why));
                }
            };
            match saving.await {
                Ok(revision) => {
                    base.set(revision);
                    written.borrow_mut().push(revision);
                    Ok(())
                }
                Err(error) => {
                    eprintln!("{} was not saved: {error}", words.named);
                    if matches!(error, StorageError::StaleRevision { .. }) {
                        conflicted.set(true);
                    }
                    Err(failure(words.not_saved))
                }
            }
        })
    }
}

/// The working copy of one visit, from one stored state.
pub(crate) struct Draft<C: Clone + Eq + 'static> {
    pub session: Entity<EditSession<C>>,
    /// Every revision this visit has read or written, so that a read older
    /// than a save is not taken for a change made elsewhere.
    written: Rc<RefCell<Vec<RevisionId>>>,
    /// Set when storage holds what this visit may not write over.
    conflicted: Rc<Cell<bool>>,
    /// The message of the structure toast still offering Undo.
    toast: Option<SharedString>,
}

impl<C: Clone + Eq + 'static> Draft<C> {
    pub(crate) fn new(
        edited: Edited,
        content: C,
        revision: RevisionId,
        words: &'static Words,
        save: impl Fn(&mut AsyncApp, C, HistorySessionId, RevisionId) -> Result<Saving, Refused>
        + 'static,
        cx: &mut App,
    ) -> Self {
        let written = Rc::new(RefCell::new(vec![revision]));
        let conflicted: Rc<Cell<bool>> = Rc::default();
        let port: Rc<dyn RevisionPort<C>> = Rc::new(Port {
            words,
            save: Rc::new(save),
            base: Rc::new(Cell::new(revision)),
            written: written.clone(),
            conflicted: conflicted.clone(),
            cx: cx.to_async(),
        });
        Self {
            session: cx.new(|cx| EditSession::new(edited, content, port, cx)),
            written,
            conflicted,
            toast: None,
        }
    }

    /// Whether this visit has read or written `revision`.
    pub(crate) fn knows(&self, revision: RevisionId) -> bool {
        self.written.borrow().contains(&revision)
    }
}

/// The content before a structural change, for its toast's **Undo**.
#[derive(Clone)]
pub(crate) struct Before<C> {
    content: C,
    added: Option<Added>,
    /// How many changes the session had counted once it was made.
    changes: u64,
}

/// A page that edits a structure through a [`Draft`]. It says what differs;
/// the provided methods do the rest.
pub(crate) trait StructureEditor: PaneOwner {
    type Content: Clone + Eq + 'static;

    const WORDS: &'static Words;

    fn draft(&self) -> &Draft<Self::Content>;
    fn draft_mut(&mut self) -> &mut Draft<Self::Content>;
    fn overlays(&self) -> &OverlayHost;
    fn sections(content: &mut Self::Content) -> &mut MassSections<Self::Item>;

    /// `content` after `edit`, or `None` when the domain refuses it.
    fn edited(
        &self,
        content: Self::Content,
        edit: Edit<Self::Item>,
        cx: &App,
    ) -> Option<Self::Content>;

    /// The same for a keystroke of a rename.
    fn typed(
        &mut self,
        content: Self::Content,
        edit: Edit<Self::Item>,
        cx: &App,
    ) -> Option<Self::Content> {
        self.edited(content, edit, cx)
    }

    /// The rename being typed is over.
    fn settled(&mut self) {}

    fn editable(&self) -> bool {
        true
    }

    /// Saves what the outline asks for.
    fn apply(&mut self, change: Change<Self::Item>, cx: &mut Context<Self>) -> bool {
        if !self.editable() {
            return false;
        }
        let session = self.draft().session.clone();
        match change {
            Change::Typing(edit) => {
                let content = session.read(cx).content().clone();
                let Some(next) = self.typed(content, edit, cx) else {
                    return false;
                };
                session.update(cx, |session, cx| {
                    session.text_edited(|content| *content = next, cx);
                });
                true
            }
            Change::Settled => {
                self.settled();
                self.flush(cx);
                true
            }
            Change::Structure { edit, done, added } => {
                let content = session.read(cx).content().clone();
                let Some(next) = self.edited(content, edit, cx) else {
                    return false;
                };
                self.commit_undoably(next, done, added, RETRY_FIRST, cx)
            }
        }
    }

    /// Makes `next` the content, saved at once as its own step of Undo, or
    /// says why not; `retry` is for a save that failed.
    fn commit(&mut self, next: Self::Content, retry: &'static str, cx: &mut Context<Self>) -> bool {
        // A page can turn read-only while a toast's **Undo** is still up.
        if !self.editable() {
            return false;
        }
        let taken = self.draft().session.clone().update(cx, |session, cx| {
            session.structural(EditPoint::Structural, |content| *content = next, cx)
        });
        if !taken {
            self.refused(retry, cx);
        }
        taken
    }

    /// [`Self::commit`], with a toast that takes the change back. `added` is
    /// what the change added, which naming does not put out of reach.
    fn commit_undoably(
        &mut self,
        next: Self::Content,
        done: SharedString,
        added: Option<Added>,
        retry: &'static str,
        cx: &mut Context<Self>,
    ) -> bool {
        let content = self.draft().session.read(cx).content().clone();
        if !self.commit(next, retry, cx) {
            return false;
        }
        let before = Before {
            content,
            added,
            changes: self.change_count(cx),
        };
        self.offer_undo(done, before, cx);
        true
    }

    fn offer_undo(
        &mut self,
        done: SharedString,
        before: Before<Self::Content>,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_toast(cx);
        let editor = cx.weak_entity();
        let toast = Toast::confirmation(done.clone()).undo("Undo", move |window, cx| {
            let before = before.clone();
            let _ = editor.update(cx, |editor, cx| editor.take_back(before, window, cx));
        });
        self.draft_mut().toast = Some(done);
        self.overlays().clone().notify(toast, cx);
    }

    fn dismiss_toast(&mut self, cx: &mut Context<Self>) {
        if let Some(toast) = self.draft_mut().toast.take() {
            self.overlays().clone().dismiss_toast(toast, cx);
        }
    }

    /// A toast's **Undo**: the content as it was before that change. Refused
    /// once something else has changed; naming what was added does not count.
    fn take_back(
        &mut self,
        before: Before<Self::Content>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The toast takes the keyboard with it.
        self.return_to_outline(window, cx);
        if self.change_count(cx) == before.changes {
            // A save in flight refuses Undo, so wait for it.
            let flush = self.request_navigation(cx);
            cx.spawn_in(window, async move |this, cx| {
                let guard = flush.await;
                let _ = this.update(cx, |this, cx| {
                    if guard == NavigationGuard::Proceed && this.change_count(cx) == before.changes
                    {
                        this.undo(cx);
                    } else {
                        this.refused(RETRY_FIRST, cx);
                    }
                });
            })
            .detach();
            return;
        }
        let mut without = self.draft().session.read(cx).content().clone();
        let sections = Self::sections(&mut without);
        let removed = match before.added {
            Some(Added::Item(id)) => sections.remove_item(id).is_ok(),
            Some(Added::Section(id)) => sections.remove_section(id).is_ok(),
            None => false,
        };
        if !removed || without != before.content {
            let why = Self::WORDS.changed_since;
            self.overlays().clone().notify(Toast::failure(why), cx);
            return;
        }
        self.commit(before.content, RETRY_FIRST, cx);
    }

    /// Says why an edit was not taken; `retry` is for a save that failed.
    fn refused(&self, retry: &'static str, cx: &mut Context<Self>) {
        let why = match self.save_state(cx) {
            SaveState::CouldntSave if self.is_conflicted() => Self::WORDS.changed_elsewhere,
            SaveState::CouldntSave => retry,
            SaveState::Saving => STILL_SAVING,
            SaveState::Saved => return,
        };
        self.overlays().clone().notify(Toast::failure(why), cx);
    }

    /// Ctrl+Z, or redo.
    fn step(&mut self, undo: bool, cx: &mut Context<Self>) {
        if !self.editable() {
            return;
        }
        let taken = self.draft().session.clone().update(cx, |session, cx| {
            if undo {
                session.undo(cx)
            } else {
                session.redo(cx)
            }
        });
        if !taken {
            self.refused(RETRY_FIRST, cx);
        }
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        self.step(true, cx);
    }

    fn save_state(&self, cx: &App) -> SaveState {
        self.draft().session.read(cx).save_state()
    }

    fn is_conflicted(&self) -> bool {
        self.draft().conflicted.get()
    }

    /// How many changes this visit has made.
    fn change_count(&self, cx: &App) -> u64 {
        self.draft().session.read(cx).change_count()
    }

    /// Writes what is pending; see [`EditSession::request_navigation`].
    fn request_navigation(&mut self, cx: &mut Context<Self>) -> Task<NavigationGuard> {
        self.draft()
            .session
            .clone()
            .update(cx, |session, cx| session.request_navigation(cx))
    }

    /// Writes pending text now, without leaving.
    fn flush(&mut self, cx: &mut Context<Self>) {
        self.draft()
            .session
            .clone()
            .update(cx, |session, cx| session.focus_left(cx));
    }

    fn retry_save(&mut self, cx: &mut Context<Self>) {
        self.draft()
            .session
            .clone()
            .update(cx, |session, cx| session.retry_save(cx));
    }

    /// Ends the session. `discard` drops what could not be saved. A page may
    /// have more to close, so where it has a `leave` of its own, callers use
    /// that: the planner's also closes its slideover.
    fn end(&mut self, discard: bool, cx: &mut Context<Self>) {
        self.dismiss_toast(cx);
        self.draft().session.clone().update(cx, |session, cx| {
            if discard {
                session.leave_without_saving(cx);
            } else {
                session.leave(cx);
            }
        });
    }
}

/// Ctrl+Z and redo reach `step` from `element`, on a page or on a slideover.
pub(crate) fn edit_keys<E: InteractiveElement>(
    element: E,
    step: impl Fn(bool, &mut App) + 'static,
) -> E {
    let step = Rc::new(step);
    let redo = step.clone();
    element
        .key_context(EDIT_SESSION_CONTEXT)
        .on_action(move |_: &Undo, _, cx| step(true, cx))
        .on_action(move |_: &Redo, _, cx| redo(false, cx))
}

/// What [`edit_keys`] does for `editor`.
pub(crate) fn steps<E: StructureEditor>(editor: WeakEntity<E>) -> impl Fn(bool, &mut App) {
    move |undo, cx| {
        let _ = editor.update(cx, |editor, cx| editor.step(undo, cx));
    }
}

/// Says that someone else saved first, and offers their state.
pub(crate) fn conflict_banner(
    selector: &'static str,
    words: &'static Words,
    reload: (&'static str, &'static str),
    on_reload: impl Fn(&mut Window, &mut App) + 'static,
    environment: UiEnvironment,
    gutter: f32,
) -> Div {
    let palette = tokens::palette(environment.appearance());
    let gap = px(environment
        .preferences()
        .scale
        .apply(tokens::spacing::RELATED));
    let (id, label) = reload;
    div()
        .debug_selector(move || selector.into())
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(gap)
        .px(px(gutter))
        .py(gap)
        .bg(rgb(palette.surface_secondary))
        .child(
            div()
                .text_color(rgb(palette.warning))
                .child(words.changed_elsewhere),
        )
        .child(
            Button::new(id, label, environment)
                .on_surface(palette.surface_secondary)
                .on_activate(on_reload),
        )
}
