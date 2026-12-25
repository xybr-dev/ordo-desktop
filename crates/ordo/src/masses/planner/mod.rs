//! The Mass Planner: one visit to one Mass (T3.8).
//!
//! [`Planner`] owns the visit's [`EditSession`], so autosave, Undo and leaving
//! work as they do for a template, and it owns the outline and the panes. The
//! page around it, its header and notices, belongs to the Masses index.

mod items;
mod save;
mod view;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use domain::{
    identity::{MassPlanId, RevisionId},
    mass_planning::PlanItem,
    mass_sections::SectionError,
    revisions::EditPoint,
};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, SharedString,
    Subscription, Task, Window, prelude::*,
};
use storage::MassPlanContent;
use ui::overlay::{OverlayHost, Toast};

use self::save::{Port, Written, edited};
use crate::{
    commands::registry::{EDIT_SESSION_CONTEXT, Redo, Undo},
    edit_session::{EditSession, Edited, NavigationGuard, RevisionPort, SaveState},
    mass_structure::{Added, Change, Edit, Host, Outline},
    masses::index::store::MassesStore,
    songs::LibraryStore,
    three_panes::{PaneOwner, Panes, Widths, pick_closes},
};

/// `DESIGN.md`'s narrowest list, editor and Inspector.
const WIDTHS: Widths = Widths {
    outline: 240.0,
    middle: 520.0,
    details: 300.0,
};
const RETRY_FIRST: &str = "Retry the save before changing the outline.";
const STILL_SAVING: &str = "Still saving. Try again.";
pub(crate) const CHANGED_ELSEWHERE: &str = "This Mass was changed elsewhere. Nothing was \
    overwritten, and your latest changes aren\u{2019}t saved.";

/// What the page knows of the Mass and the panes don't.
pub(crate) struct Facts {
    /// Label and value, for the Inspector of a section.
    pub details: Vec<(&'static str, String)>,
    /// Whether it, or its Celebration, is archived.
    pub archived: bool,
    pub past: bool,
}

/// The content before a structural change, for its toast's **Undo**.
#[derive(Clone)]
struct Before {
    content: MassPlanContent,
    added: Option<Added>,
    /// How many changes the session had counted once it was made.
    changes: u64,
}

/// The working copy and its outline, from one stored state of the plan.
struct Visit {
    session: Entity<EditSession<MassPlanContent>>,
    outline: Entity<Outline<PlanItem>>,
    written: Written,
    conflicted: Rc<Cell<bool>>,
    _observers: [Subscription; 2],
}

pub(crate) struct Planner {
    plan: MassPlanId,
    store: Entity<MassesStore>,
    library: Entity<LibraryStore>,
    overlays: OverlayHost,
    visit: Visit,
    facts: Facts,
    /// Whether this visit may edit the Mass even though it is past: it was not
    /// past at some moment of the visit, or the operator said so.
    unlocked: bool,
    panes: Panes,
    /// The window the panes were last drawn in, to close a slideover from
    /// where there is none at hand.
    window: Option<AnyWindowHandle>,
    /// The message of the structure toast still offering Undo.
    toast: Option<SharedString>,
    /// The item as it was before the rename being typed.
    renaming: Option<PlanItem>,
    /// The details are one Tab stop; the arrows walk them.
    details_focus: FocusHandle,
    detail: usize,
    /// The detail last scrolled into view.
    revealed: Rc<Cell<Option<usize>>>,
    _follow: Subscription,
}

impl Planner {
    /// `None` when the plan can't be read.
    pub(in crate::masses) fn new(
        plan: MassPlanId,
        store: Entity<MassesStore>,
        library: Entity<LibraryStore>,
        overlays: OverlayHost,
        facts: Facts,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let (content, revision) = stored(plan, &store, cx)?;
        Some(cx.new(|cx| {
            let visit = visit(plan, &store, content, revision, cx);
            let follow = cx.observe(&store, |planner: &mut Self, _, cx| planner.follow(cx));
            let panes = Panes::new("plan", "Inspector", WIDTHS, overlays.clone(), cx);
            Self {
                plan,
                store,
                library,
                overlays,
                visit,
                unlocked: false,
                facts,
                panes,
                window: None,
                toast: None,
                renaming: None,
                details_focus: cx.focus_handle().tab_stop(true),
                detail: 0,
                // Focus by the pointer leaves the scroll where it is.
                revealed: Rc::new(Cell::new(Some(0))),
                _follow: follow,
            }
        }))
    }

    /// Takes what the page knows now. A past Mass becomes read-only only when
    /// it was past all along.
    pub(crate) fn set_facts(&mut self, facts: Facts, cx: &mut Context<Self>) {
        self.facts = facts;
        self.open_facts(cx);
    }

    /// Applies what the page knows to the outline.
    pub(crate) fn open_facts(&mut self, cx: &mut Context<Self>) {
        self.unlocked |= !self.facts.past;
        let read_only = !self.editable();
        self.visit
            .outline
            .update(cx, |outline, cx| outline.set_read_only(read_only, cx));
    }

    fn editable(&self) -> bool {
        !self.facts.archived && self.unlocked
    }

    /// Whether the Mass is past and still read-only for that reason alone.
    pub(crate) fn locked_as_past(&self) -> bool {
        self.facts.past && !self.facts.archived && !self.unlocked
    }

    /// **Edit past plan** (Decision 37).
    pub(crate) fn unlock(&mut self, cx: &mut Context<Self>) {
        self.unlocked = true;
        cx.notify();
    }

    /// Shows a state of the plan that someone else saved, when nothing of this
    /// visit would be lost.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.save_state(cx) == SaveState::Saved
            && let Some((content, revision)) = stored(self.plan, &self.store, cx)
            && !self.visit.written.borrow().contains(&revision)
        {
            self.take(content, revision, cx);
        }
        cx.notify();
    }

    /// Takes the stored plan again, dropping what could not be saved.
    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some((content, revision)) = stored(self.plan, &self.store, cx) {
            self.take(content, revision, cx);
        }
    }

    fn take(&mut self, content: MassPlanContent, revision: RevisionId, cx: &mut Context<Self>) {
        self.dismiss_toast(cx);
        self.renaming = None;
        self.visit = visit(self.plan, &self.store, content, revision, cx);
        let read_only = !self.editable();
        self.visit
            .outline
            .update(cx, |outline, cx| outline.set_read_only(read_only, cx));
        cx.notify();
    }

    pub(crate) fn save_state(&self, cx: &App) -> SaveState {
        self.visit.session.read(cx).save_state()
    }

    pub(crate) fn is_conflicted(&self) -> bool {
        self.visit.conflicted.get()
    }

    /// Saves what the outline asks for.
    fn apply(&mut self, change: Change<PlanItem>, cx: &mut Context<Self>) -> bool {
        if !self.editable() {
            return false;
        }
        match change {
            Change::Typing(edit) => {
                let content = self.visit.session.read(cx).content().clone();
                let Some(next) = self.typed(content, edit, cx) else {
                    return false;
                };
                self.visit.session.update(cx, |session, cx| {
                    session.text_edited(|content| *content = next, cx);
                });
                true
            }
            Change::Settled => {
                self.renaming = None;
                self.visit
                    .session
                    .update(cx, |session, cx| session.focus_left(cx));
                true
            }
            Change::Structure { edit, done, added } => {
                let content = self.visit.session.read(cx).content().clone();
                let Some(next) = self.edited(&content, edit, cx) else {
                    return false;
                };
                let taken = self.visit.session.update(cx, |session, cx| {
                    session.structural(EditPoint::Structural, |content| *content = next, cx)
                });
                if !taken {
                    self.refused(cx);
                    return false;
                }
                let before = Before {
                    content,
                    added,
                    changes: self.visit.session.read(cx).change_count(),
                };
                self.offer_undo(done, before, cx);
                true
            }
        }
    }

    fn edited(
        &self,
        content: &MassPlanContent,
        edit: Edit<PlanItem>,
        cx: &App,
    ) -> Option<MassPlanContent> {
        edited(self.store.read(cx).records(), self.plan, content, edit)
    }

    /// A keystroke of a rename. Typing the old name back gives the item back as
    /// it was, its title still its template's if it was.
    fn typed(
        &mut self,
        mut content: MassPlanContent,
        edit: Edit<PlanItem>,
        cx: &App,
    ) -> Option<MassPlanContent> {
        if let Edit::ReplaceItem(item) = &edit {
            if self.renaming.as_ref().map(PlanItem::id) != Some(item.id()) {
                self.renaming = content.sections.item(item.id()).cloned();
            }
            let before = self.renaming.as_ref()?;
            if before.title() == item.title() {
                let back: Result<(), SectionError> = content.sections.replace_item(before.clone());
                return back.ok().map(|()| content);
            }
        }
        self.edited(&content, edit, cx)
    }

    fn offer_undo(&mut self, done: SharedString, before: Before, cx: &mut Context<Self>) {
        self.dismiss_toast(cx);
        let planner = cx.weak_entity();
        let toast = Toast::confirmation(done.clone()).undo("Undo", move |window, cx| {
            let before = before.clone();
            let _ = planner.update(cx, |planner, cx| planner.take_back(before, window, cx));
        });
        self.toast = Some(done);
        self.overlays.notify(toast, cx);
    }

    fn dismiss_toast(&mut self, cx: &mut Context<Self>) {
        if let Some(toast) = self.toast.take() {
            self.overlays.dismiss_toast(toast, cx);
        }
    }

    /// A toast's **Undo**: the content as it was before that change. Refused
    /// once something else has changed; naming what was added does not count.
    fn take_back(&mut self, before: Before, window: &mut Window, cx: &mut Context<Self>) {
        // The toast takes the keyboard with it.
        self.return_to_outline(window, cx);
        let session = self.visit.session.clone();
        if session.read(cx).change_count() == before.changes {
            // A save in flight refuses Undo, so wait for it.
            let flush = session.update(cx, |session, cx| session.request_navigation(cx));
            cx.spawn_in(window, async move |this, cx| {
                let guard = flush.await;
                let _ = this.update(cx, |this, cx| {
                    if guard == NavigationGuard::Proceed
                        && this.visit.session.read(cx).change_count() == before.changes
                    {
                        this.undo(cx);
                    } else {
                        this.refused(cx);
                    }
                });
            })
            .detach();
            return;
        }
        let mut without = session.read(cx).content().sections.clone();
        let removed = match before.added {
            Some(Added::Item(id)) => without.remove_item(id).is_ok(),
            Some(Added::Section(id)) => without.remove_section(id).is_ok(),
            None => false,
        };
        if !removed || without != before.content.sections {
            let why = "Nothing was undone: the Mass has changed since. \
                       Ctrl+Z takes back the latest change.";
            self.overlays.notify(Toast::failure(why), cx);
            return;
        }
        let taken = session.update(cx, |session, cx| {
            session.structural(
                EditPoint::Structural,
                |content| *content = before.content,
                cx,
            )
        });
        if !taken {
            self.refused(cx);
        }
    }

    /// Says why an edit was not taken.
    fn refused(&self, cx: &mut Context<Self>) {
        let why = match self.save_state(cx) {
            SaveState::CouldntSave if self.is_conflicted() => CHANGED_ELSEWHERE,
            SaveState::CouldntSave => RETRY_FIRST,
            SaveState::Saving => STILL_SAVING,
            SaveState::Saved => return,
        };
        self.overlays.notify(Toast::failure(why), cx);
    }

    /// Ctrl+Z.
    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        if self.editable()
            && !self
                .visit
                .session
                .update(cx, |session, cx| session.undo(cx))
        {
            self.refused(cx);
        }
    }

    pub(crate) fn redo(&mut self, cx: &mut Context<Self>) {
        if self.editable()
            && !self
                .visit
                .session
                .update(cx, |session, cx| session.redo(cx))
        {
            self.refused(cx);
        }
    }

    /// Writes what is pending; see [`EditSession::request_navigation`].
    pub(crate) fn request_navigation(&mut self, cx: &mut Context<Self>) -> Task<NavigationGuard> {
        self.visit
            .session
            .update(cx, |session, cx| session.request_navigation(cx))
    }

    pub(crate) fn retry_save(&mut self, cx: &mut Context<Self>) {
        self.visit
            .session
            .update(cx, |session, cx| session.retry_save(cx));
    }

    /// Ends the visit. `discard` drops what could not be saved.
    pub(crate) fn leave(&mut self, discard: bool, cx: &mut Context<Self>) {
        self.dismiss_toast(cx);
        // A slideover does not outlive its page.
        if let Some(window) = self.window {
            let planner = cx.entity();
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    planner.update(cx, |planner, cx| planner.close_side(window, cx));
                });
            });
        }
        self.visit.session.update(cx, |session, cx| {
            if discard {
                session.leave_without_saving(cx);
            } else {
                session.leave(cx);
            }
        });
    }
}

/// The content and revision of the plan as last read.
fn stored(
    plan: MassPlanId,
    store: &Entity<MassesStore>,
    cx: &App,
) -> Option<(MassPlanContent, RevisionId)> {
    let found = store.read(cx).records().plans.plan(plan).ok()?;
    Some((MassPlanContent::from(found), found.revision()))
}

fn visit(
    plan: MassPlanId,
    store: &Entity<MassesStore>,
    content: MassPlanContent,
    revision: RevisionId,
    cx: &mut Context<Planner>,
) -> Visit {
    let written: Written = Rc::new(RefCell::new(vec![revision]));
    let conflicted: Rc<Cell<bool>> = Rc::default();
    let port: Rc<dyn RevisionPort<MassPlanContent>> = Rc::new(Port {
        store: store.downgrade(),
        plan,
        base: Rc::new(Cell::new(revision)),
        written: written.clone(),
        conflicted: conflicted.clone(),
        cx: cx.to_async(),
    });
    let session = cx.new(|cx| EditSession::new(Edited::MassPlan(plan), content, port, cx));
    let planner = cx.weak_entity();
    let read = session.clone();
    let host = Host {
        title: "Mass outline".into(),
        sections: Rc::new(move |cx: &App| read.read(cx).content().sections.clone()),
        describe: Rc::new(items::describe),
        retitle: Rc::new(items::retitle),
        additions: items::additions(),
        apply: Rc::new(move |change, cx| {
            planner
                .update(cx, |planner, cx| planner.apply(change, cx))
                .unwrap_or(false)
        }),
    };
    let picked = pick_closes(cx.weak_entity());
    let outline = cx.new(|cx| Outline::new(host, cx).on_pick(picked));
    let observers = [
        // The panes read the selection even while the outline isn't drawn.
        cx.observe(&session, |planner: &mut Planner, _, cx| {
            planner
                .visit
                .outline
                .update(cx, |outline, cx| outline.follow(cx));
            planner.follow(cx);
        }),
        cx.observe(&outline, |_, _, cx| cx.notify()),
    ];
    Visit {
        session,
        outline,
        written,
        conflicted,
        _observers: observers,
    }
}

/// Ctrl+Z and redo reach the planner from `element`, on the page or on a
/// slideover.
pub(crate) fn edit_keys<E: InteractiveElement>(
    element: E,
    undo: impl Fn(bool, &mut App) + 'static,
) -> E {
    let undo = Rc::new(undo);
    let redo = undo.clone();
    element
        .key_context(EDIT_SESSION_CONTEXT)
        .on_action(move |_: &Undo, _, cx| undo(true, cx))
        .on_action(move |_: &Redo, _, cx| redo(false, cx))
}
