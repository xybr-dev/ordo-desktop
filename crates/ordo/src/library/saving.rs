//! How a reusable entry is saved while it is edited: one edit session over its
//! name and content, so that both are written in order, each over the revision
//! the write before it made (Decisions 113 and 140).

use std::{
    cell::{Cell, RefCell},
    future::Future,
    pin::Pin,
    rc::Rc,
};

use domain::{
    identity::{HistorySessionId, RevisionId, Timestamp},
    revisions::EditPoint,
};
use gpui::{App, AppContext as _, AsyncApp, Entity, SharedString, Task};
use storage::{NamedContent, StorageError};

use crate::{
    edit_session::{
        CommitPoint, EditSession, Edited, NavigationGuard, RevisionPort, SaveFailure, SaveState,
    },
    themes::runtime::StoreFuture,
};

/// An entry as the store last wrote or listed it.
#[derive(Clone)]
pub(crate) struct Head<C> {
    pub state: NamedContent<C>,
    pub revision: RevisionId,
    pub edited_at: Timestamp,
}

/// Where one entry's saves go. `expected` is the revision the change was made
/// over; a newer one refuses the write.
pub(crate) trait Writes<C>: 'static {
    fn rename(
        &self,
        name: String,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<C>>;

    fn save(
        &self,
        content: C,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<C>>;
}

/// Told of each write that stood.
pub(crate) type OnWritten<C> = Rc<dyn Fn(Head<C>, &mut App)>;

/// What the store holds, as far as this session knows.
struct Stored<C> {
    head: RefCell<Head<C>>,
    /// Set when the store holds a newer revision than the session's.
    conflicted: Cell<bool>,
}

struct Port<C> {
    writes: Rc<dyn Writes<C>>,
    stored: Rc<Stored<C>>,
    on_written: OnWritten<C>,
    cx: AsyncApp,
}

fn failure<C>(stored: &Stored<C>, error: &StorageError) -> SaveFailure {
    eprintln!("a Library entry was not saved: {error}");
    let message = if matches!(error, StorageError::StaleRevision { .. }) {
        stored.conflicted.set(true);
        "This entry was changed elsewhere."
    } else {
        "The entry couldn\u{2019}t be saved."
    };
    SaveFailure {
        message: SharedString::from(message),
    }
}

impl<C: Clone + Eq + 'static> RevisionPort<NamedContent<C>> for Port<C> {
    fn commit(
        &self,
        value: NamedContent<C>,
        point: CommitPoint,
    ) -> Pin<Box<dyn Future<Output = Result<(), SaveFailure>>>> {
        let (writes, stored) = (self.writes.clone(), self.stored.clone());
        let (on_written, cx) = (self.on_written.clone(), self.cx.clone());
        Box::pin(async move {
            let Some(session) = point.session else {
                return Err(SaveFailure {
                    message: "An entry is saved as edits.".into(),
                });
            };
            let written = |head: Head<C>| {
                stored.head.replace(head.clone());
                cx.update(|cx| on_written(head, cx));
            };
            // Read into locals: no borrow is held across a write.
            let (renamed, expected) = {
                let head = stored.head.borrow();
                (head.state.name != value.name, head.revision)
            };
            if renamed {
                let head = writes
                    .rename(value.name, session, expected)
                    .await
                    .map_err(|error| failure(&stored, &error))?;
                written(head);
            }
            let (edited, expected) = {
                let head = stored.head.borrow();
                (head.state.content != value.content, head.revision)
            };
            if edited {
                let head = writes
                    .save(value.content, session, expected)
                    .await
                    .map_err(|error| failure(&stored, &error))?;
                written(head);
            }
            Ok(())
        })
    }
}

/// The working copy of one entry, saving as it changes. The owner flushes it
/// with [`Saving::request_navigation`] before dropping it.
pub(crate) struct Saving<C: Clone + Eq + 'static> {
    session: Entity<EditSession<NamedContent<C>>>,
    stored: Rc<Stored<C>>,
}

impl<C: Clone + Eq + 'static> Clone for Saving<C> {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            stored: self.stored.clone(),
        }
    }
}

impl<C: Clone + Eq + 'static> Saving<C> {
    pub(crate) fn new(
        edited: Edited,
        head: Head<C>,
        writes: Rc<dyn Writes<C>>,
        on_written: OnWritten<C>,
        cx: &mut App,
    ) -> Self {
        let committed = head.state.clone();
        let stored = Rc::new(Stored {
            head: RefCell::new(head),
            conflicted: Cell::new(false),
        });
        let port: Rc<dyn RevisionPort<NamedContent<C>>> = Rc::new(Port {
            writes,
            stored: stored.clone(),
            on_written,
            cx: cx.to_async(),
        });
        let session = cx.new(|cx| EditSession::new(edited, committed, port, cx));
        Self { session, stored }
    }

    pub(crate) fn session(&self) -> &Entity<EditSession<NamedContent<C>>> {
        &self.session
    }

    /// The latest name and content, saved or not.
    pub(crate) fn content<'a>(&self, cx: &'a App) -> &'a NamedContent<C> {
        self.session.read(cx).content()
    }

    /// The entry as the store last wrote it for this session.
    pub(crate) fn head(&self) -> Head<C> {
        self.stored.head.borrow().clone()
    }

    pub(crate) fn conflicted(&self) -> bool {
        self.stored.conflicted.get()
    }

    /// The store now holds a newer revision than the one edited here.
    pub(crate) fn overtaken(&self) {
        self.stored.conflicted.set(true);
    }

    pub(crate) fn state(&self, cx: &App) -> SaveState {
        self.session.read(cx).save_state()
    }

    pub(crate) fn changes(&self, cx: &App) -> u64 {
        self.session.read(cx).change_count()
    }

    /// Typed text: one step of Undo for each typing session.
    pub(crate) fn typed(&self, apply: impl FnOnce(&mut NamedContent<C>), cx: &mut App) {
        self.session
            .update(cx, |session, cx| session.text_edited(apply, cx));
    }

    /// A change that is a step of its own. False when nothing changed or a
    /// failed save refuses it.
    pub(crate) fn change(&self, apply: impl FnOnce(&mut NamedContent<C>), cx: &mut App) -> bool {
        self.session.update(cx, |session, cx| {
            session.structural(EditPoint::Structural, apply, cx)
        })
    }

    /// Writes what is pending now, as when focus leaves a text.
    pub(crate) fn flush(&self, cx: &mut App) {
        self.session
            .update(cx, |session, cx| session.focus_left(cx));
    }

    /// Resolves once everything is written, or a write failed.
    pub(crate) fn request_navigation(&self, cx: &mut App) -> Task<NavigationGuard> {
        self.session
            .update(cx, |session, cx| session.request_navigation(cx))
    }

    pub(crate) fn retry(&self, cx: &mut App) {
        // A rename may have been written before the save after it failed.
        let written = self.stored.head.borrow().state.clone();
        self.session.update(cx, |session, cx| {
            session.partly_committed(written);
            session.retry_save(cx);
        });
    }

    /// [`Self::retry`], with `fix` first taking out of what waits to be written
    /// what can't be stored. It is given what was last written.
    pub(crate) fn retry_without(
        &self,
        fix: impl Fn(&mut NamedContent<C>, &NamedContent<C>),
        cx: &mut App,
    ) {
        let written = self.stored.head.borrow().state.clone();
        self.session.update(cx, |session, cx| {
            session.partly_committed(written);
            session.rewrite_unsaved(fix);
            session.retry_save(cx);
        });
    }

    /// Why a failed save holds changes back, or `None` while none does.
    pub(crate) fn held_back(&self, cx: &App) -> Option<&'static str> {
        (self.state(cx) == SaveState::CouldntSave).then(|| {
            if self.conflicted() {
                "This entry was changed elsewhere. Discard your changes and reload it first."
            } else {
                "Couldn\u{2019}t save. Retry the save first."
            }
        })
    }

    /// The visit is over and everything is written.
    pub(crate) fn leave(&self, cx: &mut App) {
        self.session.update(cx, |session, cx| session.leave(cx));
    }

    /// Drops what could not be written.
    pub(crate) fn leave_without_saving(&self, cx: &mut App) {
        self.session
            .update(cx, |session, cx| session.leave_without_saving(cx));
    }

    /// Editor Undo or Redo. Answers why it was refused; having nothing to step
    /// to is not said.
    pub(crate) fn step(&self, undo: bool, cx: &mut App) -> Option<&'static str> {
        let accepted = self.session.update(cx, |session, cx| {
            if undo {
                session.undo(cx)
            } else {
                session.redo(cx)
            }
        });
        match self.state(cx) {
            _ if accepted => None,
            SaveState::CouldntSave => self.held_back(cx),
            SaveState::Saving => Some("Still saving. Try again."),
            SaveState::Saved => None,
        }
    }
}
