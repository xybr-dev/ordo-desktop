//! Masses → Templates: the parish's Mass templates (Decisions 77, 79, 220 and
//! 286).
//!
//! One [`TemplateLibrary`] lives as long as the shell. The shell draws its
//! header action and its page; everything inside them is decided here.

pub(crate) mod cards;
mod editor;
pub(crate) mod history;
mod naming;
pub(crate) mod store;
#[cfg(test)]
mod tests;
mod view;

use std::{cell::Cell, collections::HashMap, rc::Rc};

use domain::identity::{MassTemplateId, RevisionId};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, EntityId, FocusHandle, IntoElement as _,
    SharedString, Subscription, Task, WeakEntity, Window, prelude::*,
};
use ui::{
    accessibility::RegionRegistry,
    assets::icon,
    environment::UiEnvironment,
    overlay::{Overlay, OverlayHost, Toast},
    primitives::{
        Availability,
        button::{Button, Tone},
        selection::{Choice, SelectionState},
    },
    scroll::Scroll,
    tokens,
};

use crate::{
    edit_session::NavigationGuard, history::time, shell::SAVE_GUARD_TITLE, songs::LibraryStore,
    three_panes::PaneOwner,
};
pub(crate) use cards::{Row, RowAction};
use editor::TemplateEditor;
use naming::{NameDialog, Naming};
use store::{TemplateSource, TemplateWrite, TemplatesState, TemplatesStore, Written};

/// The name a toast gives a template whose own cannot be read.
const UNREADABLE_NAME: &str = "the template that can\u{2019}t be read";
/// The same, where it starts a sentence.
const UNREADABLE_SUBJECT: &str = "The template that can\u{2019}t be read";

/// The write that takes a change back.
#[derive(Clone)]
pub(crate) enum Undo {
    /// Give the role back, only while `taker` still has it.
    ChooseFallback {
        id: MassTemplateId,
        name: String,
        language: &'static str,
        taker: MassTemplateId,
    },
    Archive {
        id: MassTemplateId,
        name: String,
    },
    Unarchive {
        id: MassTemplateId,
        name: String,
        /// A damaged fallback was archived, so its language has none.
        damaged_fallback: bool,
    },
    /// Unarchive a former fallback and give it the role again.
    Refallback {
        id: MassTemplateId,
        name: String,
        language: &'static str,
    },
}

fn fallback_message(name: &str, language: &str) -> String {
    format!("{name} is the {language} fallback.")
}

/// What runs once the editor has been left.
pub(crate) type Then = Rc<dyn Fn(&mut Window, &mut App)>;

/// `toast` with an **Undo** that makes the writes of `undo`.
fn offering_undo(toast: Toast, undo: Option<Undo>, library: WeakEntity<TemplateLibrary>) -> Toast {
    let Some(undo) = undo else {
        return toast;
    };
    toast.undo("Undo", move |window, cx| {
        let _ = library.update(cx, |library, cx| library.undo(undo.clone(), window, cx));
    })
}

pub(crate) struct TemplateLibrary {
    store: Entity<TemplatesStore>,
    overlays: OverlayHost,
    show_archived: bool,
    /// The language the list is filtered to.
    language: Option<&'static str>,
    filter: SelectionState,
    focus: HashMap<MassTemplateId, FocusHandle>,
    new_focus: FocusHandle,
    /// What takes focus once the next frame draws it; `Some(None)` is **New
    /// template**.
    pending_focus: Option<Option<MassTemplateId>>,
    /// Where focus goes when the naming dialog closes.
    return_to: Option<Option<MassTemplateId>>,
    naming: Option<Entity<NameDialog>>,
    /// The open editor, which takes the list's place.
    editor: Option<Entity<TemplateEditor>>,
    _editor_observer: Option<Subscription>,
    /// The flush a departure is waiting on.
    departing: Option<Task<()>>,
    scroll: Scroll,
    /// The row the page last scrolled into view.
    revealed: Rc<Cell<Option<MassTemplateId>>>,
    _observer: Subscription,
}

impl TemplateLibrary {
    /// The list over `source`, loading once `library` has opened the parish
    /// database.
    pub(crate) fn new(
        source: Rc<dyn TemplateSource>,
        library: &Entity<LibraryStore>,
        overlays: OverlayHost,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = cx.new(|cx| TemplatesStore::new(source, library, cx));
        let observer = cx.observe(&store, |_, _, cx| cx.notify());
        let filter = SelectionState::new(vec![Choice::new("All languages")], Some(0), cx);
        Self {
            store,
            overlays,
            show_archived: false,
            language: None,
            filter,
            focus: HashMap::new(),
            new_focus: cx.focus_handle().tab_stop(true),
            pending_focus: None,
            return_to: None,
            naming: None,
            editor: None,
            _editor_observer: None,
            departing: None,
            scroll: Scroll::new(),
            revealed: Rc::default(),
            _observer: observer,
        }
    }

    #[cfg(test)]
    pub(crate) fn store(&self) -> &Entity<TemplatesStore> {
        &self.store
    }

    #[cfg(test)]
    pub(crate) fn naming(&self) -> Option<&Entity<NameDialog>> {
        self.naming.as_ref()
    }

    /// Whether the row for `id`, or **New template** for `None`, holds the
    /// keyboard.
    #[cfg(test)]
    pub(crate) fn is_focused(&self, id: Option<MassTemplateId>, window: &Window) -> bool {
        match id {
            Some(id) => self.focus.get(&id).is_some_and(|h| h.is_focused(window)),
            None => self.new_focus.is_focused(window),
        }
    }

    /// The rows shown now.
    pub(crate) fn rows(&self, cx: &App) -> Vec<Row> {
        let store = self.store.read(cx);
        if *store.state() != TemplatesState::Ready {
            return Vec::new();
        }
        let (now, offset) = (::time::OffsetDateTime::now_utc(), time::local_offset());
        cards::rows(store.list(), self.show_archived, self.language, |at| {
            time::day_in_a_line(at, now, offset)
        })
    }

    fn set_show_archived(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_archived = show;
        cx.notify();
    }

    fn set_language(&mut self, language: Option<&'static str>, cx: &mut Context<Self>) {
        self.language = language;
        cx.notify();
    }

    /// Whether the editor is open.
    pub(crate) fn editing(&self) -> bool {
        self.editor.is_some()
    }

    /// Opens a template in the editor. An archived or damaged one is not
    /// offered it.
    fn edit(&mut self, id: MassTemplateId, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let mut records = store.list().templates.iter();
        let found =
            records.find(|record| record.template.id() == id && !record.template.is_archived());
        let Some(record) = found.cloned() else { return };
        let (store, overlays) = (self.store.downgrade(), self.overlays.clone());
        let library = cx.weak_entity();
        let language = record.template.language();
        let fallback = Rc::new(move |name: String, window: &mut Window, cx: &mut App| {
            let _ = library.update(cx, |library, cx| {
                library.use_as_fallback(id, name, language, true, window, cx);
            });
        });
        let library = cx.weak_entity();
        let history = Rc::new(move |window: &mut Window, cx: &mut App| {
            let _ = library.update(cx, |library, cx| library.show_history(id, window, cx));
        });
        let editor =
            cx.new(|cx| TemplateEditor::new(&record, store, overlays, fallback, history, cx));
        editor.update(cx, |editor, cx| editor.focus_outline(cx));
        self._editor_observer = Some(cx.observe(&editor, |_, _, cx| cx.notify()));
        self.editor = Some(editor);
        cx.notify();
    }

    /// Opens the History of `id`, unless another surface is open.
    pub(crate) fn show_history(
        &mut self,
        id: MassTemplateId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlays.depth(cx) > 0 {
            return;
        }
        let templates = self.store.read(cx).templates();
        let name = templates.template(id).ok().map(|t| t.name().to_owned());
        let request = history::Request {
            id,
            name,
            store: self.store.clone(),
            host: self.overlays.clone(),
            library: cx.weak_entity(),
        };
        history::open(request, window, cx);
    }

    /// The open editor of `id` and how many changes it has seen.
    pub(crate) fn editor_mark(&self, id: MassTemplateId, cx: &App) -> Option<(EntityId, u64)> {
        let editor = self.editor.as_ref()?;
        let held = editor.read(cx);
        (held.id() == id).then(|| (editor.entity_id(), held.change_count(cx)))
    }

    /// Writes what the open editor of `id` has pending.
    pub(crate) fn flush_editor(
        &mut self,
        id: MassTemplateId,
        cx: &mut Context<Self>,
    ) -> Task<NavigationGuard> {
        match self.editor.clone() {
            Some(editor) if editor.read(cx).id() == id => {
                editor.update(cx, |editor, cx| editor.request_navigation(cx))
            }
            _ => Task::ready(NavigationGuard::Proceed),
        }
    }

    /// Shows the restored `revision` in the open editor, rebuilt so that its
    /// Undo cannot write the old content back. The answer is what to say
    /// instead of the confirmation: the editor holds edits made since `mark`
    /// was taken, which are kept, or the template couldn't be read again.
    pub(crate) fn restored(
        &mut self,
        id: MassTemplateId,
        mark: Option<(EntityId, u64)>,
        revision: RevisionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<SharedString> {
        let read = self.store.read(cx).lists(id, revision);
        let unread = (!read).then(|| history::UNREAD.into());
        let Some(editor) = self.editor.clone() else {
            return unread;
        };
        let held = editor.read(cx);
        if held.id() != id {
            return unread;
        }
        // An editor opened since the restore was sent starts from nothing.
        let before = mark
            .filter(|(marked, _)| *marked == editor.entity_id())
            .map_or(0, |(_, changes)| changes);
        if held.change_count(cx) != before || !held.is_saved(cx) {
            return unread.or_else(|| Some(history::EDITS_KEPT.into()));
        }
        self.close_side(window, cx);
        self.close_editor(false, cx);
        // Old content must not come back under "Restored".
        if read {
            self.edit(id, cx);
            self.pending_focus = None;
        }
        unread
    }

    /// Closes a slideover of the editor, which would otherwise outlive it.
    fn close_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |editor, cx| editor.close_side(window, cx));
        }
    }

    /// Drops the editor and returns focus to its row. `discard` drops what
    /// could not be saved.
    fn close_editor(&mut self, discard: bool, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.take() else {
            return;
        };
        let id = editor.update(cx, |editor, cx| {
            editor.leave(discard, cx);
            editor.id()
        });
        self._editor_observer = None;
        self.focus_on(Some(id), cx);
    }

    /// Writes what is pending without leaving, as entering Presenter Mode
    /// does. A History still waiting for a save is not opened afterwards.
    pub(crate) fn flush(&mut self, cx: &mut Context<Self>) {
        // A leave still waiting on a save is given up: its dialog would open
        // over the Presenter.
        self.departing = None;
        if let Some(editor) = &self.editor {
            editor.update(cx, |editor, cx| {
                editor.cancel_history();
                editor.flush(cx);
            });
        }
    }

    /// Leaves the editor and runs `then`. What is pending is written first; a
    /// failed save asks, unless `quiet`, where the operator's choice to go
    /// stands (nothing may cover the Presenter).
    pub(crate) fn leave_then(
        &mut self,
        then: Then,
        quiet: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor.clone() else {
            window.defer(cx, move |window, cx| then(window, cx));
            return;
        };
        let flush = editor.update(cx, |editor, cx| editor.request_navigation(cx));
        self.departing = Some(cx.spawn_in(window, async move |this, cx| {
            let guard = flush.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.departing = None;
                if guard == NavigationGuard::Blocked && !quiet {
                    this.ask_to_leave(then, window, cx);
                    return;
                }
                if guard == NavigationGuard::Blocked {
                    eprintln!("ordo: a Mass template could not be saved before leaving");
                }
                this.close_side(window, cx);
                this.close_editor(false, cx);
                // `then` may read this page.
                window.defer(cx, move |window, cx| then(window, cx));
            });
        }));
    }

    /// The dialog a failed save opens on the way out. After a conflict a retry
    /// could only fail again, so it is not offered.
    fn ask_to_leave(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let conflicted = editor.read(cx).is_conflicted();
        let weak = cx.weak_entity();
        let retry = {
            let (weak, then) = (weak.clone(), then.clone());
            move |window: &mut Window, cx: &mut App| {
                editor.update(cx, |editor, cx| editor.retry_save(cx));
                let then = then.clone();
                let _ = weak.update(cx, |this, cx| this.leave_then(then, false, window, cx));
            }
        };
        let leave = {
            let overlays = self.overlays.clone();
            move |window: &mut Window, cx: &mut App| {
                overlays.close_top(window, cx);
                let _ = weak.update(cx, |this, cx| {
                    this.close_side(window, cx);
                    this.close_editor(true, cx);
                });
                let then = then.clone();
                window.defer(cx, move |window, cx| then(window, cx));
            }
        };
        let dialog = Overlay::dialog(SAVE_GUARD_TITLE);
        let dialog = if conflicted {
            dialog
                .description(
                    "This template was changed elsewhere. Leaving now would lose your \
                     latest changes.",
                )
                .primary("Keep editing", |_, _| {})
        } else {
            dialog
                .description("Leaving now would lose the changes that aren\u{2019}t saved.")
                .primary("Retry save", retry)
                .secondary("Keep editing", |_, _| {})
        };
        let dialog =
            dialog.leading_gated("Leave without saving", |_| Availability::Available, leave);
        self.overlays.open(dialog, window, cx);
        cx.notify();
    }

    /// Takes the stored template again, dropping what could not be saved.
    fn reload_editor(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.editor.as_ref().map(|editor| editor.read(cx).id()) else {
            return;
        };
        // The failed save has already read the newer content.
        self.close_editor(true, cx);
        self.edit(id, cx);
    }

    fn focus_on(&mut self, id: Option<MassTemplateId>, cx: &mut Context<Self>) {
        self.pending_focus = Some(id);
        cx.notify();
    }

    fn return_to(&mut self, id: Option<MassTemplateId>) {
        self.return_to = Some(id);
    }

    /// Clears a language filter that would hide a template just made in
    /// `language`.
    fn show_language(&mut self, language: &str, cx: &mut Context<Self>) {
        if self.language.is_some_and(|shown| shown != language) {
            self.set_language(None, cx);
        }
    }

    fn dialog_closed(&mut self, cx: &mut Context<Self>) {
        self.naming = None;
        if let Some(id) = self.return_to.take() {
            self.focus_on(id, cx);
        }
        // A finished write may be waiting for the surface to go.
        cx.notify();
    }

    fn open_naming(
        &mut self,
        naming: Naming,
        from: Option<MassTemplateId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.naming.is_some() || self.overlays.depth(cx) > 0 {
            return;
        }
        self.return_to = Some(from);
        self.naming = Some(NameDialog::open(
            naming,
            self.store.clone(),
            cx.weak_entity(),
            self.overlays.clone(),
            window,
            cx,
        ));
        cx.notify();
    }

    /// The name a toast gives the template `id`.
    fn name_of(&self, id: MassTemplateId, cx: &App) -> String {
        let templates = self.store.read(cx).templates();
        templates
            .template(id)
            .map_or_else(|_| UNREADABLE_NAME.to_owned(), |t| t.name().to_owned())
    }

    /// The name of the readable template that is the fallback for `language`.
    fn fallback_of(&self, language: &str, cx: &App) -> Option<String> {
        let templates = self.store.read(cx).templates();
        let holder = templates
            .templates()
            .find(|t| t.is_fallback() && t.language() == language);
        holder.map(|holder| holder.name().to_owned())
    }

    /// What to say on archiving `id`, judged by who holds the role now, and
    /// what takes the archiving back.
    fn archiving(&self, id: MassTemplateId, name: String, cx: &App) -> (String, Undo) {
        let store = self.store.read(cx);
        let template = store.templates().template(id).ok();
        let language = template
            .filter(|template| template.is_fallback())
            .map(|template| template.language());
        let damaged_fallback = store
            .list()
            .damaged
            .iter()
            .any(|damaged| damaged.id == id && damaged.is_fallback);
        let mut done = format!("Archived {name}. New Celebrations won\u{2019}t offer it.");
        let undo = match language {
            Some(language) => {
                done.push_str(&format!(
                    " {language} has no fallback until another is chosen."
                ));
                Undo::Refallback { id, name, language }
            }
            None => {
                if damaged_fallback {
                    done.push_str(" Its language has no fallback until another is chosen.");
                }
                Undo::Unarchive {
                    id,
                    name,
                    damaged_fallback,
                }
            }
        };
        (done, undo)
    }

    /// Runs a row's action.
    pub(crate) fn act_on(
        &mut self,
        id: MassTemplateId,
        action: RowAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.name_of(id, cx);
        let template = self.store.read(cx).templates().template(id).ok();
        let language = template.map(|template| template.language());
        match action {
            RowAction::Edit => self.edit(id, cx),
            RowAction::History => self.show_history(id, window, cx),
            RowAction::Duplicate => {
                let Some(language) = language else { return };
                let naming = Naming::Duplicate {
                    source: id,
                    source_name: name,
                    language,
                };
                self.open_naming(naming, Some(id), window, cx);
            }
            RowAction::UseAsFallback => {
                if let Some(language) = language {
                    self.use_as_fallback(id, name, language, true, window, cx);
                }
            }
            RowAction::Archive => {
                let (done, undo) = self.archiving(id, name, cx);
                let then = self.after_archiving(id, cx);
                let write = TemplateWrite::Archive(id);
                self.run(write, done, then, Some(undo), window, cx);
            }
            RowAction::Restore => {
                let mut done = format!("Restored {name}.");
                // Restoring gives no role back, so say when nothing holds it.
                if let Some(language) = language
                    && self.fallback_of(language, cx).is_none()
                {
                    done.push_str(&format!(
                        " {language} has no fallback until another is chosen."
                    ));
                }
                let undo = Some(Undo::Archive { id, name });
                let write = TemplateWrite::Unarchive(id);
                self.run(write, done, Some(id), undo, window, cx);
            }
        }
    }

    /// Makes a template the fallback and names who lost the role. With
    /// `offer_undo`, Undo is offered when a readable template held it.
    fn use_as_fallback(
        &mut self,
        id: MassTemplateId,
        name: String,
        language: &'static str,
        offer_undo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let write = TemplateWrite::ChooseFallback(id);
        let task = self.store.update(cx, |store, cx| store.write(write, cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(written) => {
                        let mut done = fallback_message(&name, language);
                        let mut undo = None;
                        if let Some(previous) = written.previous {
                            let held = this.store.read(cx).templates().template(previous);
                            let was = held.map(|held| held.name().to_owned()).ok();
                            let subject = was.as_deref().unwrap_or(UNREADABLE_SUBJECT);
                            done.push_str(&format!(" {subject} no longer is."));
                            undo = was.filter(|_| offer_undo).map(|name| Undo::ChooseFallback {
                                id: previous,
                                name,
                                language,
                                taker: id,
                            });
                        }
                        let toast = Toast::confirmation(done);
                        let toast = offering_undo(toast, undo, cx.weak_entity());
                        this.overlays.notify(toast, cx);
                    }
                    Err(message) => this.fail(&message, cx),
                }
                this.focus_on(Some(id), cx);
            });
        })
        .detach();
    }

    /// Writes, then says `done`, offering `undo`, and focuses `then`; or says
    /// why not and focuses the row acted on.
    fn run(
        &mut self,
        write: TemplateWrite,
        done: String,
        then: Option<MassTemplateId>,
        undo: Option<Undo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let acted_on = write.target();
        let task = self.store.update(cx, |store, cx| store.write(write, cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| {
                let next = match outcome {
                    Ok(_) => {
                        let toast = Toast::confirmation(done);
                        let toast = offering_undo(toast, undo, cx.weak_entity());
                        this.overlays.notify(toast, cx);
                        then
                    }
                    Err(message) => {
                        this.fail(&message, cx);
                        acted_on
                    }
                };
                this.focus_on(next, cx);
            });
        })
        .detach();
    }

    /// Takes a change back, which offers no further Undo. A choice of
    /// fallback made since the change is left alone.
    fn undo(&mut self, undo: Undo, window: &mut Window, cx: &mut Context<Self>) {
        let (write, done, then) = match undo {
            Undo::ChooseFallback {
                id,
                name,
                language,
                taker,
            } => {
                let templates = self.store.read(cx).templates();
                let taker = templates.template(taker);
                if taker.is_ok_and(|taker| taker.is_fallback()) {
                    self.use_as_fallback(id, name, language, false, window, cx);
                } else {
                    let now = self.fallback_of(language, cx).map_or_else(
                        || format!("{language} has no fallback now."),
                        |holder| format!("{holder} is the {language} fallback now."),
                    );
                    let toast = Toast::failure(format!("Nothing was undone. {now}"));
                    self.overlays.notify(toast, cx);
                }
                return;
            }
            Undo::Archive { id, name } => {
                let (done, _) = self.archiving(id, name, cx);
                let then = self.after_archiving(id, cx);
                (TemplateWrite::Archive(id), done, Some(then))
            }
            Undo::Unarchive {
                id,
                name,
                damaged_fallback,
            } => {
                let mut done = format!("Restored {name}.");
                if damaged_fallback {
                    done.push_str(" It is no longer its language\u{2019}s fallback.");
                }
                (TemplateWrite::Unarchive(id), done, None)
            }
            Undo::Refallback { id, name, language } => {
                let Some(holder) = self.fallback_of(language, cx) else {
                    self.refallback(id, name, language, window, cx);
                    return;
                };
                let done = format!("Restored {name}. {holder} stays the {language} fallback.");
                (TemplateWrite::Unarchive(id), done, None)
            }
        };
        let then = then.unwrap_or_else(|| write.target());
        self.run(write, done, then, None, window, cx);
    }

    /// Unarchives a former fallback and gives it the role again. When only the
    /// first write succeeds, says who holds the role now.
    fn refallback(
        &mut self,
        id: MassTemplateId,
        name: String,
        language: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let write = TemplateWrite::UnarchiveAsFallback(id);
        let task = self.store.update(cx, |store, cx| store.write(write, cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(Written {
                        role_refused: None, ..
                    }) => {
                        let done = format!("Restored {name}. It is the {language} fallback again.");
                        this.overlays.notify(Toast::confirmation(done), cx);
                    }
                    Ok(Written {
                        role_refused: Some(reason),
                        ..
                    }) => {
                        let now = this.fallback_of(language, cx).map_or_else(
                            || format!("{language} has no fallback."),
                            |holder| fallback_message(&holder, language),
                        );
                        let failure = format!(
                            "Restored {name}, but couldn't make it the {language} fallback \
                             again. {now} {reason}"
                        );
                        this.overlays.notify(Toast::failure(failure), cx);
                    }
                    Err(message) => this.fail(&message, cx),
                }
                this.focus_on(Some(id), cx);
            });
        })
        .detach();
    }

    /// What takes focus once `id` is archived: itself while archived rows show,
    /// else the row beside it.
    fn after_archiving(&self, id: MassTemplateId, cx: &App) -> Option<MassTemplateId> {
        if self.show_archived {
            return Some(id);
        }
        let shown: Vec<MassTemplateId> = self.rows(cx).iter().map(|row| row.id).collect();
        let at = shown.iter().position(|row| *row == id)?;
        let before = at.checked_sub(1).and_then(|at| shown.get(at));
        shown.get(at + 1).or(before).copied()
    }

    fn fail(&self, message: &str, cx: &mut App) {
        let failure = format!("Couldn't save. {message}");
        self.overlays.notify(Toast::failure(failure), cx);
    }

    /// **New template**, or the empty list's **Create template**.
    fn new_button(
        &self,
        id: &'static str,
        label: &'static str,
        environment: UiEnvironment,
        cx: &Context<Self>,
    ) -> Button {
        let weak = cx.weak_entity();
        let button = Button::new(id, label, environment)
            .icon(icon::PLUS)
            .tone(Tone::Primary)
            .on_surface(tokens::palette(environment.appearance()).surface)
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.open_naming(Naming::New, None, window, cx);
                });
            });
        if *self.store.read(cx).state() == TemplatesState::Ready {
            button
        } else {
            button.availability(Availability::unavailable(
                "The Mass templates haven\u{2019}t been read yet",
            ))
        }
    }

    /// The tab's action in the workspace header; the editor has none.
    pub(crate) fn header_action(
        &mut self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.editor.is_some() {
            return None;
        }
        let button = self
            .new_button("templates-new-button", "New template", environment, cx)
            .track_focus(&self.new_focus);
        Some(
            gpui::div()
                .debug_selector(|| "templates-new".into())
                .child(button)
                .into_any_element(),
        )
    }

    /// The page the shell hosts under the Masses header, `width` wide. An open
    /// editor makes its panes regions of `regions`; the list is the shell's to
    /// wrap.
    pub(crate) fn render_page(
        &mut self,
        regions: &mut RegionRegistry,
        environment: UiEnvironment,
        gutter: f32,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(editor) = self.editor.clone() {
            let back = cx.weak_entity();
            let reload = cx.weak_entity();
            return editor.update(cx, |editor, cx| {
                editor.render(
                    move |window, cx| {
                        let _ = back.update(cx, |this, cx| {
                            this.leave_then(Rc::new(|_, _| {}), false, window, cx);
                        });
                    },
                    move |_, cx| {
                        let _ = reload.update(cx, |this, cx| this.reload_editor(cx));
                    },
                    regions,
                    environment,
                    gutter,
                    width,
                    window,
                    cx,
                )
            });
        }
        // A row behind an open surface must not take the keyboard from it.
        if self.overlays.depth(cx) == 0
            && let Some(id) = self.pending_focus.take()
        {
            // A row asked for again is brought back into view again.
            self.revealed.set(None);
            let shown = id.filter(|id| self.rows(cx).iter().any(|row| row.id == *id));
            let handle = match shown {
                Some(id) => self.row_focus(id, cx),
                None => self.new_focus.clone(),
            };
            // The row is drawn by this very render, so focus moves after it.
            window
                .spawn(cx, async move |cx| {
                    cx.update(|window, cx| handle.focus(window, cx)).ok();
                })
                .detach();
        }
        view::render(self, environment, gutter, window, cx)
    }

    fn row_focus(&mut self, id: MassTemplateId, cx: &mut App) -> FocusHandle {
        self.focus
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }
}
