//! The Theme Library: the Themes destination of the rail (Decisions 103, 222
//! and 284).
//!
//! One [`ThemeLibrary`] lives as long as the shell. The shell draws its header
//! actions and its page; everything inside them is decided here.

pub(crate) mod cards;
mod naming;
pub(crate) mod store;
#[cfg(test)]
mod tests;
pub(crate) mod view;

use std::{cell::Cell, collections::HashMap, rc::Rc};

use domain::{
    identity::{RevisionId, ThemeId},
    themes::{ThemeSettings, ordo_black},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, IntoElement as _, SharedString,
    Subscription, WeakEntity, Window, prelude::*,
};
use storage::AssetUpload;
use ui::{
    assets::icon,
    environment::UiEnvironment,
    overlay::{Overlay, OverlayHost, Toast},
    primitives::{
        Availability,
        button::{Button, Tone},
    },
    scroll::Scroll,
    tokens,
};

use cards::DAMAGED;
pub(crate) use cards::{Card, CardAction};
use naming::{NameDialog, Naming};
use store::{ThemeLibrarySource, ThemeWrite, ThemesState, ThemesStore};

use super::{editor::ThemeEditor, history};
use crate::{
    masses::templates::Then,
    songs::{
        LibraryStore,
        import_review::{FilePicker, SystemPicker},
    },
};

/// The write that takes a change back, and what is said once it has.
#[derive(Clone)]
pub(crate) enum Undo {
    /// Brings back the revision a save replaced.
    Save {
        id: ThemeId,
        name: SharedString,
        back_to: RevisionId,
        from: RevisionId,
    },
    Rename {
        id: ThemeId,
        name: String,
        from: RevisionId,
    },
    SetDefault {
        id: Option<ThemeId>,
        name: String,
    },
    Archive {
        id: ThemeId,
        name: SharedString,
    },
    Unarchive {
        id: ThemeId,
        name: SharedString,
    },
}

impl Undo {
    /// Gives a just renamed Theme its `previous` name. `None` when the Theme
    /// was not read back.
    fn rename(id: ThemeId, previous: String, store: &ThemesStore) -> Option<Self> {
        let themes = &store.list().themes;
        let record = themes.iter().find(|record| record.theme.id() == id)?;
        Some(Self::Rename {
            id,
            name: previous,
            from: record.theme.revision(),
        })
    }
}

/// What follows a card's write.
enum After {
    /// The confirmation offers the Undo, if there is one.
    Offer(Option<Undo>),
    /// The write was itself an Undo.
    Undone,
}

fn archived_message(name: &str) -> String {
    format!("Archived {name}. Mass plans that use it keep it.")
}

fn default_message(name: &str) -> String {
    format!("{name} is the parish default for new Mass plans.")
}

/// The question about unsaved changes (Decision 101): save them, keep editing
/// or discard them. `conflicted` changes can't be saved over what is stored, so
/// `save` is not offered. `losing` names what would lose them.
pub(in crate::themes) fn unsaved_question(
    title: String,
    losing: &str,
    conflicted: bool,
    save: impl Fn(&mut Window, &mut App) + 'static,
    discard: impl Fn(&mut Window, &mut App) + 'static,
) -> Overlay {
    let dialog = Overlay::dialog(title);
    let dialog = if conflicted {
        dialog
            .description(format!(
                "This Theme was changed somewhere else, so your changes can\u{2019}t be \
                 saved over it. {losing} would lose them."
            ))
            .primary("Keep editing", |_, _| {})
    } else {
        dialog
            .description(format!(
                "{losing} would lose the changes that aren\u{2019}t saved."
            ))
            .primary("Save changes", save)
            .secondary("Keep editing", |_, _| {})
    };
    dialog.leading_gated("Discard changes", |_| Availability::Available, discard)
}

/// `toast` with an **Undo** that makes the one write of `undo`.
pub(crate) fn offering_undo(
    toast: Toast,
    undo: Option<Undo>,
    library: WeakEntity<ThemeLibrary>,
) -> Toast {
    let Some(undo) = undo else {
        return toast;
    };
    toast.undo("Undo", move |window, cx| {
        let _ = library.update(cx, |library, cx| library.undo(undo.clone(), window, cx));
    })
}

/// The way back of an editor opened from the Theme chooser of a Mass.
struct MassVisit {
    back: Then,
    /// The Theme the editor was closed on; `None` is Ordo Black.
    left: Option<ThemeId>,
}

pub(crate) struct ThemeLibrary {
    store: Entity<ThemesStore>,
    overlays: OverlayHost,
    show_archived: bool,
    /// The card last chosen or created; `Some(None)` is Ordo Black.
    selected: Option<Option<ThemeId>>,
    focus: HashMap<Option<ThemeId>, FocusHandle>,
    /// The card that takes focus once the next frame draws it.
    pending_focus: Option<Option<ThemeId>>,
    /// The card focus goes to when the naming dialog closes.
    return_to: Option<Option<ThemeId>>,
    naming: Option<Entity<NameDialog>>,
    /// The Theme Editor, which takes the page's place while open.
    editor: Option<Entity<ThemeEditor>>,
    /// Set while the editor is one opened from a Mass, or was until now.
    visit: Option<MassVisit>,
    /// How the editor asks for a picture file.
    picker: Rc<dyn FilePicker>,
    /// Where the operator goes once the leave question is answered: the latest
    /// way out asked for.
    way_out: Option<Then>,
    _editor_observer: Option<Subscription>,
    scroll: Scroll,
    /// The card the page last scrolled into view.
    revealed: Rc<Cell<Option<Option<ThemeId>>>>,
    _observer: Subscription,
}

impl ThemeLibrary {
    /// A Library over `source`, loading once `library` has opened the parish
    /// database.
    pub(crate) fn new(
        source: Rc<dyn ThemeLibrarySource>,
        library: &Entity<LibraryStore>,
        overlays: OverlayHost,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = cx.new(|cx| ThemesStore::new(source, library, cx));
        let observer = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            overlays,
            show_archived: false,
            selected: None,
            focus: HashMap::new(),
            pending_focus: None,
            return_to: None,
            naming: None,
            editor: None,
            visit: None,
            picker: Rc::new(SystemPicker),
            way_out: None,
            _editor_observer: None,
            scroll: Scroll::new(),
            revealed: Rc::default(),
            _observer: observer,
        }
    }

    /// Replaces how picture files are picked, for a test.
    #[cfg(test)]
    pub(crate) fn set_picker(&mut self, picker: Rc<dyn FilePicker>) {
        self.picker = picker;
    }

    #[cfg(test)]
    pub(crate) fn store(&self) -> &Entity<ThemesStore> {
        &self.store
    }

    #[cfg(test)]
    pub(crate) fn naming(&self) -> Option<&Entity<NameDialog>> {
        self.naming.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn selected(&self) -> Option<Option<ThemeId>> {
        self.selected
    }

    /// Whether the card for `id` holds the keyboard.
    #[cfg(test)]
    pub(crate) fn card_is_focused(&self, id: Option<ThemeId>, window: &Window) -> bool {
        self.focus.get(&id).is_some_and(|h| h.is_focused(window))
    }

    #[cfg(test)]
    pub(crate) fn editor(&self) -> Option<&Entity<ThemeEditor>> {
        self.editor.as_ref()
    }

    pub(crate) fn editing(&self) -> bool {
        self.editor.is_some()
    }

    /// Whether the open editor holds changes that are not saved yet.
    pub(crate) fn unsaved(&self, cx: &App) -> bool {
        self.editor.as_ref().is_some_and(|editor| {
            let editor = editor.read(cx);
            editor.is_dirty() || editor.is_saving()
        })
    }

    /// Opens the editor on a Theme; `None` shows Ordo Black.
    fn edit(&mut self, id: Option<ThemeId>, cx: &mut Context<Self>) {
        let record = id.and_then(|id| self.store.read(cx).record(id).cloned());
        if id.is_some() && record.is_none() {
            return;
        }
        // A copy made in the editor keeps the way back; a card opens without one.
        if self.editor.is_none() {
            self.visit = None;
        }
        let (store, overlays) = (self.store.clone(), self.overlays.clone());
        let library = cx.weak_entity();
        let picker = self.picker.clone();
        let editor = cx.new(|cx| ThemeEditor::new(record, store, library, overlays, picker, cx));
        self._editor_observer = Some(cx.observe(&editor, |_, _, cx| cx.notify()));
        self.editor = Some(editor);
        self.selected = Some(id);
        cx.notify();
    }

    /// Whether the editor can open `id` now. When it can't, the Themes are read
    /// again, for the next try.
    pub(crate) fn can_edit(&self, id: Option<ThemeId>, cx: &mut Context<Self>) -> bool {
        let Some(id) = id else { return true };
        let record = self.store.read(cx).record(id);
        let found = record.is_some_and(|record| record.archived_at.is_none());
        if !found && self.store.read(cx).can_retry(cx) {
            self.store.update(cx, |store, cx| store.reload(cx));
        }
        found
    }

    /// Opens the editor from the Theme chooser of a Mass, which `back` returns
    /// to. Whether it opened.
    pub(crate) fn edit_for_mass(
        &mut self,
        id: Option<ThemeId>,
        back: Then,
        cx: &mut Context<Self>,
    ) -> bool {
        let opens = self.can_edit(id, cx);
        if opens {
            self.edit(id, cx);
            self.visit = Some(MassVisit { back, left: id });
        }
        opens
    }

    /// Ends the way back to a Mass, and says which Theme the editor was closed
    /// on. `None` when there was none.
    pub(crate) fn end_visit(&mut self) -> Option<Option<ThemeId>> {
        self.visit.take().map(|visit| visit.left)
    }

    /// The open editor of `id`.
    pub(in crate::themes) fn editor_of(
        &self,
        id: ThemeId,
        cx: &App,
    ) -> Option<Entity<ThemeEditor>> {
        let editor = self.editor.as_ref()?;
        (editor.read(cx).id() == Some(id)).then(|| editor.clone())
    }

    /// **History** of a parish Theme, its slides drawn with sample `sample` of
    /// the editor's.
    pub(crate) fn open_history(
        &mut self,
        id: ThemeId,
        sample: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlays.depth(cx) > 0 {
            return;
        }
        let store = self.store.read(cx);
        let name = match store.record(id) {
            Some(record) => record.theme.name().to_owned(),
            // A damaged Theme can be recovered from its History.
            None if store.list().damaged.iter().any(|theme| theme.id == id) => DAMAGED.to_owned(),
            None => return,
        };
        let request = history::Request {
            id,
            name,
            sample,
            store: self.store.clone(),
            host: self.overlays.clone(),
            library: cx.weak_entity(),
        };
        history::open(request, window, cx);
    }

    /// Drops the editor, and with it whatever is staged.
    pub(crate) fn close_editor(&mut self, cx: &mut Context<Self>) {
        self._editor_observer = None;
        if let Some(editor) = self.editor.take() {
            let id = editor.read(cx).id();
            if let Some(visit) = &mut self.visit {
                visit.left = id;
            }
            self.focus_card(id, cx);
        }
    }

    /// The editor's **Themes** button, or **Back to Mass Theme**.
    pub(crate) fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then = match &self.visit {
            Some(visit) => visit.back.clone(),
            None => Rc::new(|_: &mut Window, _: &mut App| {}),
        };
        self.leave_editor_then(then, window, cx);
    }

    /// Runs `then` once no unsaved change stands in the way, asking about any
    /// there is. The editor is closed by then.
    pub(crate) fn leave_editor_then(
        &mut self,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.editor.clone() {
            if editor.read(cx).save_under_way() {
                editor.update(cx, |editor, _| editor.leave_after_save(then));
                return;
            }
            if editor.read(cx).is_dirty() {
                let library = cx.weak_entity();
                // Deferred: a dialog that closes now would take focus back.
                window.defer(cx, move |window, cx| {
                    let _ = library.update(cx, |library, cx| {
                        library.ask_to_leave(then, window, cx);
                    });
                });
                return;
            }
            self.close_editor(cx);
        }
        window.defer(cx, move |window, cx| then(window, cx));
    }

    fn ask_to_leave(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let (name, conflicted) = {
            let editor = editor.read(cx);
            (editor.name(), editor.is_conflicted())
        };
        let title = format!("Save changes to {name}?");
        // A Quit asked for while the question is open takes the place of the
        // way out asked about first.
        self.way_out = Some(then);
        // Asked once: a second way out meets the question already open.
        if self.overlays.top(cx).as_deref() == Some(title.as_str()) {
            return;
        }
        let discard = {
            let (library, overlays) = (cx.weak_entity(), self.overlays.clone());
            move |window: &mut Window, cx: &mut App| {
                overlays.close_top(window, cx);
                let then = library.update(cx, |library, cx| {
                    library.close_editor(cx);
                    library.way_out.take()
                });
                if let Ok(Some(then)) = then {
                    window.defer(cx, move |window, cx| then(window, cx));
                }
            }
        };
        let library = cx.weak_entity();
        let save = move |window: &mut Window, cx: &mut App| {
            let then = library.update(cx, |library, _| library.way_out.take());
            editor.update(cx, |editor, cx| {
                if let Ok(Some(then)) = then {
                    editor.leave_after_save(then);
                }
                editor.save(window, cx);
            });
        };
        let dialog = unsaved_question(title, "Leaving now", conflicted, save, discard);
        self.overlays.open(dialog, window, cx);
        cx.notify();
    }

    /// The editor's **Duplicate Theme**: asks for the copy's name.
    pub(crate) fn duplicate_from_editor(
        &mut self,
        source: String,
        settings: Box<ThemeSettings>,
        picture: Option<AssetUpload>,
        unsaved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let naming = Naming::EditorCopy {
            source,
            settings,
            picture,
            unsaved,
        };
        self.open_naming(naming, None, window, cx);
    }

    /// The header the shell draws while the editor is open, with `present` at
    /// its end.
    pub(crate) fn editor_header(
        &mut self,
        environment: UiEnvironment,
        gutter: f32,
        present: AnyElement,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.editor.clone()?;
        let from_mass = self.visit.is_some();
        Some(editor.update(cx, |editor, cx| {
            editor.render_header(environment, gutter, from_mass, present, cx)
        }))
    }

    /// Ordo Black's card.
    pub(crate) fn system_card(&self, cx: &App) -> Card {
        let store = self.store.read(cx);
        let list = (*store.state() == ThemesState::Ready).then(|| store.list());
        cards::built_in(list, store.mass_plans_using(None))
    }

    /// The parish cards shown now.
    pub(crate) fn parish_cards(&self, cx: &App) -> Vec<Card> {
        let store = self.store.read(cx);
        if *store.state() != ThemesState::Ready {
            return Vec::new();
        }
        cards::parish(
            store.list(),
            self.show_archived,
            |id| store.specimen(Some(id)).degraded,
            |id| store.mass_plans_using(Some(id)),
        )
    }

    fn archived_count(&self, cx: &App) -> usize {
        cards::archived_count(self.store.read(cx).list())
    }

    /// Another destination took the page's place.
    pub(crate) fn leave(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| store.hide(cx));
    }

    fn set_show_archived(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_archived = show;
        cx.notify();
    }

    fn focus_card(&mut self, id: Option<ThemeId>, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.pending_focus = Some(id);
        cx.notify();
    }

    /// Where focus goes when the open naming dialog closes.
    fn return_to(&mut self, id: Option<ThemeId>) {
        self.return_to = Some(id);
    }

    fn dialog_closed(&mut self, cx: &mut Context<Self>) {
        self.naming = None;
        if let Some(id) = self.return_to.take() {
            self.focus_card(id, cx);
        }
        // A finished write may be waiting for the surface to go.
        cx.notify();
    }

    fn open_naming(
        &mut self,
        naming: Naming,
        from: Option<Option<ThemeId>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.naming.is_some() || self.overlays.depth(cx) > 0 {
            return;
        }
        self.return_to = from;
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

    /// Runs a card's action.
    pub(crate) fn act_on(
        &mut self,
        id: Option<ThemeId>,
        action: CardAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = self.store.read(cx).list();
        let record = id.and_then(|id| list.themes.iter().find(|t| t.theme.id() == id));
        let name: SharedString = match (record, id) {
            (Some(record), _) => record.theme.name().to_owned().into(),
            (None, None) => ordo_black().name().to_owned().into(),
            (None, Some(_)) => "the Theme".into(),
        };
        match action {
            CardAction::Edit => self.edit(id, cx),
            CardAction::History => {
                if let Some(id) = id {
                    self.open_history(id, 0, window, cx);
                }
            }
            CardAction::Rename => {
                let Some(record) = record else { return };
                let naming = Naming::Rename {
                    id: record.theme.id(),
                    name: record.theme.name().to_owned(),
                    from: record.theme.revision(),
                };
                self.open_naming(naming, Some(id), window, cx);
            }
            CardAction::Duplicate => {
                let settings = match (record, id) {
                    (Some(record), _) => record.theme.settings().clone(),
                    (None, None) => ordo_black().settings().clone(),
                    (None, Some(_)) => return,
                };
                let naming = Naming::Duplicate {
                    source: name.to_string(),
                    settings: Box::new(settings),
                };
                self.open_naming(naming, Some(id), window, cx);
            }
            CardAction::SetDefault => {
                let done = default_message(&name);
                let after = After::Offer(self.restoring_default(cx));
                let write = ThemeWrite::SetDefault(id);
                self.run(write, done, id, after, window, cx);
            }
            CardAction::SetOrdoBlack => {
                let done = default_message(ordo_black().name());
                let after = After::Offer(self.restoring_default(cx));
                let write = ThemeWrite::SetDefault(None);
                self.run(write, done, id, after, window, cx);
            }
            CardAction::Archive => {
                if let Some(id) = id {
                    self.archive(id, name, window, cx);
                }
            }
            CardAction::Restore => {
                if let Some(theme) = id {
                    let done = format!("Restored {name}.");
                    let after = After::Offer(Some(Undo::Archive { id: theme, name }));
                    let write = ThemeWrite::Unarchive(theme);
                    self.run(write, done, id, after, window, cx);
                }
            }
        }
    }

    /// The write that would give the default role back to who has it now. A
    /// damaged Theme cannot be given it, so none is offered for one.
    fn restoring_default(&self, cx: &App) -> Option<Undo> {
        let list = self.store.read(cx).list();
        if list.damaged.iter().any(|theme| theme.is_parish_default) {
            return None;
        }
        let holder = list.themes.iter().find(|record| record.is_parish_default);
        let theme = holder.map(|record| &record.theme);
        Some(Undo::SetDefault {
            id: theme.map(|theme| theme.id()),
            name: theme.map_or(ordo_black().name(), |t| t.name()).to_owned(),
        })
    }

    /// Writes, then says `done` and focuses `then`; or says why not.
    fn run(
        &mut self,
        write: ThemeWrite,
        done: String,
        then: Option<ThemeId>,
        after: After,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = self.store.update(cx, |store, cx| store.write(write, cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| {
                match outcome {
                    Ok(_) => {
                        let toast = Toast::confirmation(done);
                        let toast = match after {
                            After::Offer(undo) => offering_undo(toast, undo, cx.weak_entity()),
                            After::Undone => toast,
                        };
                        this.overlays.notify(toast, cx);
                    }
                    Err(message) => match after {
                        After::Offer(_) => this.fail(&message, cx),
                        After::Undone => {
                            // The Undo is gone, so there is nothing to try again.
                            let why = message.strip_suffix(" Try again.").unwrap_or(&message);
                            let failure = format!("Couldn't undo. {why}");
                            this.overlays.notify(Toast::failure(failure), cx);
                        }
                    },
                }
                this.focus_card(then, cx);
            });
        })
        .detach();
    }

    /// Takes a change back with one write, which offers no further Undo.
    fn undo(&mut self, undo: Undo, window: &mut Window, cx: &mut Context<Self>) {
        let (write, done, then) = match undo {
            Undo::Save {
                id,
                name,
                back_to,
                from,
            } => {
                let done = format!("{name} is back as it was before saving.");
                (ThemeWrite::Restore(back_to, from), done, Some(id))
            }
            Undo::Rename { id, name, from } => {
                let done = format!("Renamed to {name}.");
                (ThemeWrite::Rename(id, name, from), done, Some(id))
            }
            Undo::SetDefault { id, name } => {
                (ThemeWrite::SetDefault(id), default_message(&name), id)
            }
            Undo::Archive { id, name } => {
                let then = if self.show_archived {
                    Some(id)
                } else {
                    self.neighbor(id, cx)
                };
                (ThemeWrite::Archive(id), archived_message(&name), then)
            }
            Undo::Unarchive { id, name } => {
                let done = format!("Restored {name}.");
                (ThemeWrite::Unarchive(id), done, Some(id))
            }
        };
        self.run(write, done, then, After::Undone, window, cx);
    }

    /// The parish card that takes over focus if `id`'s leaves the page.
    fn neighbor(&self, id: ThemeId, cx: &App) -> Option<ThemeId> {
        let shown: Vec<Option<ThemeId>> =
            self.parish_cards(cx).iter().map(|card| card.id).collect();
        let at = shown.iter().position(|card| *card == Some(id))?;
        let before = at.checked_sub(1).and_then(|at| shown.get(at));
        shown.get(at + 1).or(before).copied().flatten()
    }

    fn fail(&self, message: &str, cx: &mut App) {
        let failure = format!("Couldn't save. {message}");
        self.overlays.notify(Toast::failure(failure), cx);
    }

    /// Archives at once; the toast offers Undo.
    fn archive(
        &mut self,
        id: ThemeId,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let neighbor = self.neighbor(id, cx);
        let task = self
            .store
            .update(cx, |store, cx| store.write(ThemeWrite::Archive(id), cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| match outcome {
                Ok(_) => {
                    let toast = Toast::confirmation(archived_message(&name));
                    let undo = Some(Undo::Unarchive { id, name });
                    let toast = offering_undo(toast, undo, cx.weak_entity());
                    this.overlays.notify(toast, cx);
                    let then = if this.show_archived {
                        Some(id)
                    } else {
                        neighbor
                    };
                    this.focus_card(then, cx);
                }
                Err(message) => {
                    this.fail(&message, cx);
                    this.focus_card(Some(id), cx);
                }
            });
        })
        .detach();
    }

    /// The destination's actions in the workspace header.
    pub(crate) fn header_actions(
        &mut self,
        environment: UiEnvironment,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let surface = tokens::palette(environment.appearance()).surface;
        let archived = self.archived_count(cx);
        let ready = *self.store.read(cx).state() == ThemesState::Ready;
        let weak = cx.weak_entity();
        let show = self.show_archived && archived > 0;
        self.show_archived = show;
        let toggle = (archived > 0).then(|| {
            let weak = weak.clone();
            let button = Button::new(
                "themes-show-archived-button",
                format!("Show archived ({archived})"),
                environment,
            )
            .name("Show archived")
            .current(show)
            .on_surface(surface)
            .on_activate(move |_, cx| {
                let _ = weak.update(cx, |this, cx| this.set_show_archived(!show, cx));
            });
            // Narrow, the icon stands alone and the check still says it is on.
            let button = if narrow {
                let icon = if show { icon::CHECK } else { icon::PACKAGE };
                button.icon(icon).icon_only()
            } else {
                button.icon(icon::CHECK).icon_hidden(!show)
            };
            gpui::div()
                .debug_selector(|| "themes-show-archived".into())
                .child(button)
                .into_any_element()
        });
        let create = gpui::div()
            .debug_selector(|| "themes-create".into())
            .child(self.create_button("themes-create-button", ready, environment, cx))
            .into_any_element();
        toggle.into_iter().chain([create]).collect()
    }

    fn create_button(
        &self,
        id: &'static str,
        ready: bool,
        environment: UiEnvironment,
        cx: &Context<Self>,
    ) -> Button {
        let weak = cx.weak_entity();
        let button = Button::new(id, "Create parish theme", environment)
            .icon(icon::PLUS)
            .tone(Tone::Primary)
            .on_surface(tokens::palette(environment.appearance()).surface)
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.open_naming(Naming::Create, None, window, cx);
                });
            });
        if ready {
            button
        } else {
            button.availability(Availability::unavailable(
                "The parish library is not open yet",
            ))
        }
    }

    /// The page the shell hosts in its viewer region.
    pub(crate) fn render_page(
        &mut self,
        environment: UiEnvironment,
        gutter: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(editor) = self.editor.clone() {
            return editor.update(cx, |editor, cx| {
                editor.render_body(environment, gutter, window, cx)
            });
        }
        let archived = self.show_archived;
        self.store.update(cx, |store, cx| store.show(archived, cx));
        // A card behind an open surface must not take the keyboard from it.
        if self.overlays.depth(cx) == 0
            && let Some(id) = self.pending_focus.take()
        {
            // A card asked for again is brought back into view again.
            self.revealed.set(None);
            let handle = self.card_focus(id, cx);
            // The card is drawn by this very render, so focus moves after it.
            window
                .spawn(cx, async move |cx| {
                    cx.update(|window, cx| handle.focus(window, cx)).ok();
                })
                .detach();
        }
        view::render(self, environment, gutter, window, cx)
    }

    fn card_focus(&mut self, id: Option<ThemeId>, cx: &mut App) -> FocusHandle {
        self.focus
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }
}
