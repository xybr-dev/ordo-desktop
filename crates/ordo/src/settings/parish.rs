//! Settings, Parish: the parish name, the Regular Presiders and the Default
//! Mass location a new Mass copies (Decisions 89 and 280).
//!
//! What is read is edited in an [`EditSession`], which saves one change at a
//! time over what the write before it stored. A change made elsewhere is never
//! written over: the draft stays on screen until the operator discards it. The
//! entity lives as long as the shell, so text that is not stored yet is still
//! there when the operator comes back.

#[cfg(test)]
mod tests;
mod view;

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    rc::Rc,
};

use domain::{
    mass_planning::{MassDefaults, MassDefaultsError},
    revisions::EditPoint,
};
use gpui::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, SharedString, Subscription, Task,
    Window,
};
use storage::{SeenDefaults, StorageError};
use ui::{
    overlay::{Overlay, OverlayHost, Toast},
    primitives::field::{FieldEvent, FieldState},
};

use crate::{
    edit_session::{
        CommitPoint, EditSession, EditSessionEvent, Edited, NavigationGuard, RevisionPort,
        SaveFailure, SaveState,
    },
    follow::Revealed,
    songs::{LibraryState, LibraryStore, StorageSlot},
    themes::runtime::StoreFuture,
};

const RETRY_FIRST: &str = "Couldn\u{2019}t save. Retry the save first.";
const RELOAD_FIRST: &str = "Changed elsewhere. Discard your changes and reload first.";

/// Where the page reads and writes. A closed database is an empty Parish that
/// takes no write.
pub(crate) trait ParishSource {
    /// The parish name, or `None` before a Parish is created.
    fn name(&self) -> StoreFuture<Option<String>>;
    /// The stored defaults.
    fn defaults(&self) -> StoreFuture<MassDefaults>;
    /// Replaces the defaults, when they are still as `seen`.
    fn replace(&self, seen: SeenDefaults, new: MassDefaults) -> StoreFuture<()>;
}

impl ParishSource for StorageSlot {
    fn name(&self) -> StoreFuture<Option<String>> {
        match self.with(|storage| storage.parish()) {
            Some(read) => {
                Box::pin(
                    async move { Ok::<_, StorageError>(read.await?.map(|parish| parish.name)) },
                )
            }
            None => Box::pin(async { Ok(None) }),
        }
    }

    fn defaults(&self) -> StoreFuture<MassDefaults> {
        match self.with(|storage| storage.mass_defaults()) {
            Some(read) => Box::pin(read),
            None => Box::pin(async { Ok(MassDefaults::default()) }),
        }
    }

    fn replace(&self, seen: SeenDefaults, new: MassDefaults) -> StoreFuture<()> {
        match self.with(|storage| storage.replace_mass_defaults(seen, new)) {
            Some(written) => Box::pin(written),
            None => Box::pin(async { Err(StorageError::WorkerUnavailable) }),
        }
    }
}

/// The defaults were written, so whoever copies them should read again.
pub(crate) struct Saved;

/// Asks the shell for the Library's Choirs, where Choirs are managed (Decision 278).
pub(crate) struct ManageChoirs;

/// What the page knows of the stored defaults.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Load {
    Loading,
    Ready,
    /// Stored rows that can only be replaced by starting again.
    Damaged,
    /// The database did not answer.
    Unreadable,
}

/// What storage holds, as far as one visit knows.
struct Stored {
    base: RefCell<MassDefaults>,
    /// Set when the stored defaults are no longer as `base`.
    conflicted: Cell<bool>,
    damaged: Cell<bool>,
}

struct Port {
    source: Rc<dyn ParishSource>,
    stored: Rc<Stored>,
}

impl RevisionPort<MassDefaults> for Port {
    fn commit(
        &self,
        defaults: MassDefaults,
        _: CommitPoint,
    ) -> Pin<Box<dyn Future<Output = Result<(), SaveFailure>>>> {
        let stored = self.stored.clone();
        let seen = SeenDefaults::Read(stored.base.borrow().clone());
        let written = self.source.replace(seen, defaults.clone());
        Box::pin(async move {
            let Err(error) = written.await else {
                stored.base.replace(defaults);
                return Ok(());
            };
            eprintln!("ordo: the parish defaults couldn't be saved: {error}");
            match error {
                StorageError::StaleParishDefaults => stored.conflicted.set(true),
                StorageError::DamagedParishDefaults => stored.damaged.set(true),
                _ => {}
            }
            Err(SaveFailure {
                message: "The Parish settings couldn\u{2019}t be saved.".into(),
            })
        })
    }
}

/// The working copy made from one read.
struct Visit {
    session: Entity<EditSession<MassDefaults>>,
    stored: Rc<Stored>,
    _events: Subscription,
}

/// Why a change to the list was not made.
enum Refused {
    Name(MassDefaultsError),
    /// A failed save holds changes to the list back.
    Held,
}

/// The focus of one listed name, and of the row that holds it.
#[derive(Clone)]
struct RowFocus {
    name: FocusHandle,
    row: FocusHandle,
}

/// The Parish page of Settings.
pub(crate) struct ParishPage {
    source: Rc<dyn ParishSource>,
    library: Entity<LibraryStore>,
    overlays: OverlayHost,
    load: Load,
    /// `Some` once the defaults have been read.
    visit: Option<Visit>,
    name: Option<String>,
    name_unread: bool,
    add: FieldState,
    rename: FieldState,
    location: FieldState,
    /// The presider, by name, whose inline name field is open.
    renaming: Option<String>,
    add_refused: Option<SharedString>,
    rename_refused: Option<SharedString>,
    /// The location field is to show the draft at the next draw.
    location_stale: bool,
    start_failed: bool,
    reading: Option<Task<()>>,
    /// The focus of each listed name, by name, so that it follows a move.
    rows: BTreeMap<String, RowFocus>,
    /// Holds what is above the list, so that reaching it scrolls there.
    title_part: FocusHandle,
    /// Holds the add field and its button.
    add_part: FocusHandle,
    /// Holds the way to the Choirs.
    choirs_part: FocusHandle,
    revealed: Revealed,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Saved> for ParishPage {}

impl EventEmitter<ManageChoirs> for ParishPage {}

impl ParishPage {
    /// The page over `source`, which reads once `library` has opened the
    /// database.
    pub(crate) fn new(
        source: Rc<dyn ParishSource>,
        library: &Entity<LibraryStore>,
        overlays: OverlayHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let add = FieldState::new(window, cx);
        let rename = FieldState::new(window, cx);
        let location = FieldState::new(window, cx);
        let weak = cx.weak_entity();
        let typed_location = location.subscribe(cx, move |event, cx| {
            let _ = weak.update(cx, |page, cx| match event {
                FieldEvent::Changed => page.location_edited(cx),
                FieldEvent::FocusLeft => page.write_location(cx),
            });
        });
        let weak = cx.weak_entity();
        let handle = window.window_handle();
        let focus = rename.focus_handle(cx);
        let typed_name = rename.subscribe(cx, move |event, cx| {
            // A window that stops being active reports a blur while the field
            // still holds focus: the name is not finished.
            let away = handle
                .update(cx, |_, window, _| focus.is_focused(window))
                .unwrap_or(false);
            let _ = weak.update(cx, |page, cx| match event {
                FieldEvent::Changed => {
                    page.rename_refused = None;
                    cx.notify();
                }
                FieldEvent::FocusLeft if !away => page.commit_rename(cx),
                FieldEvent::FocusLeft => {}
            });
        });
        let weak = cx.weak_entity();
        let typed_add = add.subscribe(cx, move |event, cx| {
            if event == FieldEvent::Changed {
                let _ = weak.update(cx, |page, cx| {
                    page.add_refused = None;
                    cx.notify();
                });
            }
        });
        let opened = cx.observe(library, |page, _, cx| {
            if page.load == Load::Loading && page.reading.is_none() {
                page.refresh(cx);
            }
        });
        let mut page = Self {
            source,
            library: library.clone(),
            overlays,
            load: Load::Loading,
            visit: None,
            name: None,
            name_unread: false,
            add,
            rename,
            location,
            renaming: None,
            add_refused: None,
            rename_refused: None,
            location_stale: false,
            start_failed: false,
            reading: None,
            rows: BTreeMap::new(),
            title_part: cx.focus_handle(),
            add_part: cx.focus_handle(),
            choirs_part: cx.focus_handle(),
            revealed: Rc::default(),
            _subscriptions: vec![typed_location, typed_name, typed_add, opened],
        };
        page.refresh(cx);
        page
    }

    /// Reads the stored values again, unless a change is waiting to be written.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.library.read(cx).state().clone() {
            LibraryState::Loading => return,
            LibraryState::Unavailable(_) => {
                self.load = Load::Unreadable;
                cx.notify();
                return;
            }
            LibraryState::Ready => {}
        }
        if self.save_state(cx) != SaveState::Saved {
            return;
        }
        let changes = self.changes(cx);
        let source = self.source.clone();
        self.reading = Some(cx.spawn(async move |this, cx| {
            let name = source.name().await;
            let defaults = source.defaults().await;
            let _ = this.update(cx, |page, cx| {
                page.reading = None;
                page.name_unread = name.is_err();
                page.name = name.ok().flatten();
                // What was typed while this was read stands.
                if page.changes(cx) == changes && page.save_state(cx) == SaveState::Saved {
                    page.take(defaults, cx);
                }
                cx.notify();
            });
        }));
    }

    fn take(&mut self, read: Result<MassDefaults, StorageError>, cx: &mut Context<Self>) {
        match read {
            Ok(defaults) => {
                self.load = Load::Ready;
                if self.visit.is_none() || self.draft(cx) != defaults {
                    self.start_visit(defaults, cx);
                }
            }
            Err(error) => {
                eprintln!("ordo: the parish defaults couldn't be read: {error}");
                self.visit = None;
                self.load = match error {
                    StorageError::DamagedParishDefaults => Load::Damaged,
                    _ => Load::Unreadable,
                };
            }
        }
    }

    fn start_visit(&mut self, defaults: MassDefaults, cx: &mut Context<Self>) {
        let stored = Rc::new(Stored {
            base: RefCell::new(defaults.clone()),
            conflicted: Cell::new(false),
            damaged: Cell::new(false),
        });
        let port: Rc<dyn RevisionPort<MassDefaults>> = Rc::new(Port {
            source: self.source.clone(),
            stored: stored.clone(),
        });
        let session = cx.new(|cx| EditSession::new(Edited::ParishDefaults, defaults, port, cx));
        let drawn = cx.observe(&session, |_, _, cx| cx.notify());
        let saved = cx.subscribe(&session, |_, session, event: &EditSessionEvent, cx| {
            if *event == EditSessionEvent::StateChanged
                && session.read(cx).save_state() == SaveState::Saved
            {
                cx.emit(Saved);
            }
        });
        self.visit = Some(Visit {
            session,
            stored,
            _events: Subscription::join(drawn, saved),
        });
        self.location_stale = true;
    }

    /// What the page shows.
    fn draft(&self, cx: &gpui::App) -> MassDefaults {
        self.visit
            .as_ref()
            .map(|visit| visit.session.read(cx).content().clone())
            .unwrap_or_default()
    }

    fn changes(&self, cx: &gpui::App) -> u64 {
        let visit = self.visit.as_ref();
        visit.map_or(0, |visit| visit.session.read(cx).change_count())
    }

    /// Where the page stands, a save having found damage included.
    pub(crate) fn load(&self) -> Load {
        match &self.visit {
            Some(visit) if visit.stored.damaged.get() => Load::Damaged,
            _ => self.load,
        }
    }

    /// Where the save stands.
    pub(crate) fn save_state(&self, cx: &gpui::App) -> SaveState {
        let visit = self.visit.as_ref();
        visit.map_or(SaveState::Saved, |visit| {
            visit.session.read(cx).save_state()
        })
    }

    pub(crate) fn conflicted(&self) -> bool {
        let visit = self.visit.as_ref();
        visit.is_some_and(|visit| visit.stored.conflicted.get())
    }

    /// Whether writing again could succeed.
    pub(crate) fn can_retry(&self) -> bool {
        !self.conflicted() && self.load() != Load::Damaged
    }

    /// Why the list takes no change, after a failed save.
    fn held(&self, cx: &gpui::App) -> Option<&'static str> {
        (self.save_state(cx) == SaveState::CouldntSave).then(|| {
            if self.conflicted() {
                RELOAD_FIRST
            } else {
                RETRY_FIRST
            }
        })
    }

    fn location_edited(&mut self, cx: &mut Context<Self>) {
        let typed = self.location.value(cx);
        self.location_stale = false;
        if let Some(visit) = &self.visit {
            visit.session.update(cx, |session, cx| {
                session.text_edited(
                    |defaults| {
                        let typed = typed.trim();
                        // Blank is no location, so nothing can be refused.
                        let _ = defaults.set_location((!typed.is_empty()).then_some(typed));
                    },
                    cx,
                );
            });
        }
    }

    /// Writes the typed location now.
    fn write_location(&mut self, cx: &mut Context<Self>) {
        if let Some(visit) = &self.visit {
            visit
                .session
                .update(cx, |session, cx| session.focus_left(cx));
        }
    }

    /// Changes the list and saves it at once.
    fn change(
        &mut self,
        edit: impl FnOnce(&mut MassDefaults) -> Result<(), MassDefaultsError>,
        cx: &mut Context<Self>,
    ) -> Result<(), Refused> {
        let Some(visit) = &self.visit else {
            return Err(Refused::Held);
        };
        let mut next = visit.session.read(cx).content().clone();
        edit(&mut next).map_err(Refused::Name)?;
        if next == *visit.session.read(cx).content() {
            return Ok(());
        }
        let taken = visit.session.update(cx, |session, cx| {
            session.structural(EditPoint::Structural, |defaults| *defaults = next, cx)
        });
        taken.then_some(()).ok_or(Refused::Held)
    }

    /// The words for a change that was not made.
    fn refusal(&self, why: Refused, typed: &str, cx: &gpui::App) -> SharedString {
        match why {
            Refused::Name(MassDefaultsError::BlankName) => "Type a name.".into(),
            Refused::Name(MassDefaultsError::DuplicateName) => {
                format!("{} is already listed.", typed.trim()).into()
            }
            Refused::Name(MassDefaultsError::UnknownPresider) => {
                "That presider is no longer listed.".into()
            }
            Refused::Held => self.held(cx).unwrap_or(RETRY_FIRST).into(),
        }
    }

    /// Lists the name in the add field. A refused one stays there.
    fn add_presider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.add.value(cx);
        match self.change(|defaults| defaults.add_presider(&typed), cx) {
            Ok(()) => {
                self.add.set_value("", window, cx);
                self.add_refused = None;
            }
            Err(why) => self.add_refused = Some(self.refusal(why, &typed, cx)),
        }
        cx.notify();
    }

    /// Opens the inline name field of `name`. A refused rename stays open.
    fn begin_rename(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_rename(cx);
        if self.renaming.is_none() {
            self.renaming = Some(name.to_owned());
            self.rename.set_value(name.to_owned(), window, cx);
            self.rename.select_all(window, cx);
        }
        self.rename.focus(window, cx);
        cx.notify();
    }

    fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(old) = self.renaming.clone() else {
            return;
        };
        cx.notify();
        let typed = self.rename.value(cx);
        let at = position(&self.draft(cx), &old).filter(|_| typed.as_ref() != old);
        let Some(at) = at else {
            self.renaming = None;
            return;
        };
        match self.change(|defaults| defaults.rename_presider(at, &typed), cx) {
            Ok(()) => {
                self.renaming = None;
                if let Some(focus) = self.rows.remove(&old) {
                    self.rows.insert(typed.trim().to_owned(), focus);
                }
            }
            Err(why) => self.rename_refused = Some(self.refusal(why, &typed, cx)),
        }
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.renaming = None;
        self.rename_refused = None;
        cx.notify();
    }

    fn focus_row(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.row_focus(name, cx);
        window.focus(&focus.name, cx);
    }

    fn row_focus(&mut self, name: &str, cx: &mut Context<Self>) -> RowFocus {
        self.rows
            .entry(name.to_owned())
            .or_insert_with(|| RowFocus {
                name: cx.focus_handle().tab_stop(true),
                row: cx.focus_handle(),
            })
            .clone()
    }

    /// Moves `name` one place up or down, and focus with it.
    fn move_presider(
        &mut self,
        name: &str,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = position(&self.draft(cx), name) else {
            return;
        };
        let to = if down { at + 1 } else { at.saturating_sub(1) };
        // The end of the list and a held list leave the name where it is.
        let _ = self.change(|defaults| defaults.move_presider(at, to), cx);
        self.focus_row(name, window, cx);
    }

    /// Makes `name` the Default Presider, or has none when it already is.
    fn toggle_default(&mut self, name: &str, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        let Some(at) = position(&draft, name) else {
            return;
        };
        let at = (draft.default_presider() != Some(name)).then_some(at);
        // Its button is disabled while the list is held.
        let _ = self.change(|defaults| defaults.choose_default(at), cx);
    }

    fn remove_presider(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        let Some(at) = position(&draft, name) else {
            return;
        };
        let was_default = draft.default_presider() == Some(name);
        if self
            .change(|defaults| defaults.remove_presider(at), cx)
            .is_err()
        {
            return;
        }
        if self.renaming.as_deref() == Some(name) {
            self.cancel_rename(cx);
        }
        let left = self.draft(cx);
        let left = left.presiders();
        match left.get(at).or(left.last()) {
            Some(next) => self.focus_row(next, window, cx),
            None => self.add.focus(window, cx),
        }
        let page = cx.weak_entity();
        let name = name.to_owned();
        let toast =
            Toast::confirmation(format!("Removed {name}.")).undo("Undo", move |window, cx| {
                let _ = page.update(cx, |page, cx| {
                    page.put_back(&name, at, was_default, window, cx);
                });
            });
        self.overlays.notify(toast, cx);
    }

    /// Undoes a removal: the name returns to its place, and is the default
    /// again if it was and no other has been chosen since.
    fn put_back(
        &mut self,
        name: &str,
        at: usize,
        was_default: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let back = self.change(
            |defaults| {
                defaults.add_presider(name)?;
                let last = defaults.presiders().len().saturating_sub(1);
                let at = at.min(last);
                defaults.move_presider(last, at)?;
                if was_default && defaults.default_presider().is_none() {
                    defaults.choose_default(Some(at))?;
                }
                Ok(())
            },
            cx,
        );
        match back {
            Ok(()) => self.focus_row(name, window, cx),
            // The name waits in the add field until the save is retried.
            Err(why @ Refused::Held) => {
                self.add.set_value(name.to_owned(), window, cx);
                self.add_refused = Some(self.refusal(why, name, cx));
                cx.notify();
            }
            // It has been listed again since.
            Err(Refused::Name(_)) => {}
        }
    }

    /// Asks before replacing damaged defaults with empty ones.
    fn ask_to_start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let cancel = cx.focus_handle().tab_stop(true);
        let dialog = Overlay::dialog("Start again?")
            .description("The stored Regular Presiders and Default Mass location are removed. Masses already made don't change.")
            .secondary("Start again", move |_, cx| {
                let _ = page.update(cx, |page, cx| page.start_again(cx));
            })
            // The safe answer is the primary one, so the dialog starts on it.
            .primary("Cancel", |_, _| {})
            .primary_focus(&cancel);
        self.overlays.open(dialog, window, cx);
    }

    fn start_again(&mut self, cx: &mut Context<Self>) {
        let written = self
            .source
            .replace(SeenDefaults::Damaged, MassDefaults::default());
        self.start_failed = false;
        cx.spawn(async move |this, cx| {
            let outcome = written.await;
            let _ = this.update(cx, |page, cx| {
                match outcome {
                    Ok(()) => {
                        page.visit = None;
                        page.load = Load::Loading;
                        cx.emit(Saved);
                        page.refresh(cx);
                    }
                    Err(error) => {
                        eprintln!("ordo: the parish defaults couldn't be replaced: {error}");
                        page.start_failed = true;
                        // Someone else may have replaced them.
                        if matches!(error, StorageError::StaleParishDefaults) {
                            page.visit = None;
                            page.load = Load::Loading;
                            page.refresh(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Writes every text still being typed. A refused one stays in its field.
    pub(crate) fn flush(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_rename(cx);
        if !self.add.value(cx).trim().is_empty() {
            self.add_presider(window, cx);
        }
        self.write_location(cx);
    }

    /// Whether anything typed or changed is not stored.
    pub(crate) fn needs_flush(&self, cx: &gpui::App) -> bool {
        self.save_state(cx) != SaveState::Saved || self.text_left(cx)
    }

    /// Whether a name is typed that is not in the list.
    fn text_left(&self, cx: &gpui::App) -> bool {
        self.renaming
            .as_ref()
            .is_some_and(|name| self.rename.value(cx).as_ref() != name.as_str())
            || !self.add.value(cx).trim().is_empty()
    }

    /// Flushes, then resolves to `Proceed` once everything is stored, or
    /// `Blocked` when something is not.
    pub(crate) fn request_navigation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<NavigationGuard> {
        self.flush(window, cx);
        let written = self.visit.as_ref().map(|visit| {
            visit
                .session
                .update(cx, |session, cx| session.request_navigation(cx))
        });
        cx.spawn(async move |this, cx| {
            let guard = match written {
                Some(written) => written.await,
                None => NavigationGuard::Proceed,
            };
            match this.update(cx, |page, cx| page.text_left(cx)) {
                Ok(false) => guard,
                _ => NavigationGuard::Blocked,
            }
        })
    }

    /// Sends a failed write again.
    pub(crate) fn retry_save(&mut self, cx: &mut Context<Self>) {
        if let Some(visit) = &self.visit {
            visit
                .session
                .update(cx, |session, cx| session.retry_save(cx));
        }
    }

    /// Drops everything not stored and reads again.
    pub(crate) fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add.set_value("", window, cx);
        self.add_refused = None;
        self.cancel_rename(cx);
        self.visit = None;
        self.load = Load::Loading;
        self.refresh(cx);
    }
}

fn position(defaults: &MassDefaults, name: &str) -> Option<usize> {
    defaults.presiders().iter().position(|each| each == name)
}
