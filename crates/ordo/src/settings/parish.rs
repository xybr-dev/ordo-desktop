//! Settings, Parish: the parish name, the Regular Presiders and the Default
//! Mass location a new Mass copies (Decisions 89 and 280).
//!
//! The page keeps two sets of defaults: `stored`, as last read or written, and
//! `draft`, what the operator wants stored. One write at a time replaces the
//! first with the second, and nothing is written over a change made elsewhere.
//! The entity lives as long as the shell, so text that is not stored yet is
//! still there when the operator comes back.

#[cfg(test)]
mod tests;
mod view;

use std::{cell::RefCell, collections::BTreeMap, rc::Rc, time::Duration};

use domain::mass_planning::{MassDefaults, MassDefaultsError};
use gpui::{Context, EventEmitter, FocusHandle, SharedString, Subscription, Task, Window};
use storage::{SeenDefaults, StorageError};
use ui::{
    overlay::{Overlay, OverlayHost, Toast},
    primitives::field::{FieldEvent, FieldState},
};

use crate::{
    edit_session::{NavigationGuard, SaveState},
    songs::{LibraryState, LibraryStore, StorageSlot},
    themes::runtime::StoreFuture,
};

/// How long the location field rests before what is typed is saved, the same
/// pause as the other autosaving fields.
const IDLE: Duration = Duration::from_secs(1);

const CHANGED_ELSEWHERE: &str = "The Parish settings were changed elsewhere and have been read again. Your last change wasn't saved.";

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

/// The Parish page of Settings.
pub(crate) struct ParishPage {
    source: Rc<dyn ParishSource>,
    library: gpui::Entity<LibraryStore>,
    overlays: OverlayHost,
    load: Load,
    name: Option<String>,
    stored: MassDefaults,
    draft: MassDefaults,
    add: FieldState,
    rename: FieldState,
    location: FieldState,
    /// The presider, by name, whose inline name field is open.
    renaming: Option<String>,
    add_refused: Option<SharedString>,
    rename_refused: Option<SharedString>,
    /// Typed in the location field and not yet taken into `draft`.
    location_typed: bool,
    /// The location field is to show `draft` at the next draw.
    location_stale: bool,
    /// A name a refused write would have lost, to put back in the add field.
    restore_add: Option<String>,
    saving: bool,
    failed: bool,
    /// The last write met a change made elsewhere.
    conflicted: bool,
    waiters: Vec<async_channel::Sender<NavigationGuard>>,
    timer: Option<Task<()>>,
    reading: Option<Task<()>>,
    /// The focus of each listed name, by name, so that it follows a move.
    rows: BTreeMap<String, FocusHandle>,
    /// What the page last scrolled to show.
    revealed: Rc<RefCell<Option<FocusHandle>>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Saved> for ParishPage {}

impl ParishPage {
    /// The page over `source`, which reads once `library` has opened the
    /// database.
    pub(crate) fn new(
        source: Rc<dyn ParishSource>,
        library: &gpui::Entity<LibraryStore>,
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
                FieldEvent::FocusLeft => page.commit_location(cx),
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
            name: None,
            stored: MassDefaults::default(),
            draft: MassDefaults::default(),
            add,
            rename,
            location,
            renaming: None,
            add_refused: None,
            rename_refused: None,
            location_typed: false,
            location_stale: false,
            restore_add: None,
            saving: false,
            failed: false,
            conflicted: false,
            waiters: Vec::new(),
            timer: None,
            reading: None,
            rows: BTreeMap::new(),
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
        if self.saving || self.draft != self.stored {
            return;
        }
        let source = self.source.clone();
        self.reading = Some(cx.spawn(async move |this, cx| {
            let name = source.name().await;
            let defaults = source.defaults().await;
            let _ = this.update(cx, |page, cx| {
                page.reading = None;
                page.name = name.ok().flatten();
                if !page.saving && page.draft == page.stored {
                    page.take(defaults);
                    cx.notify();
                }
            });
        }));
    }

    fn take(&mut self, read: Result<MassDefaults, StorageError>) {
        match read {
            Ok(defaults) => {
                self.stored = defaults.clone();
                self.draft = defaults;
                self.location_stale = true;
                self.load = Load::Ready;
            }
            Err(StorageError::DamagedParishDefaults) => self.load = Load::Damaged,
            Err(error) => {
                eprintln!("ordo: the parish defaults couldn't be read: {error}");
                self.load = Load::Unreadable;
            }
        }
    }

    /// Where the save stands.
    pub(crate) fn save_state(&self) -> SaveState {
        if self.failed {
            SaveState::CouldntSave
        } else if self.saving || self.draft != self.stored || self.location_typed {
            SaveState::Saving
        } else {
            SaveState::Saved
        }
    }

    /// Writes `draft` over `stored` when they differ and no write is in flight.
    fn pump(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.saving || self.failed || self.draft == self.stored {
            self.answer_waiters(cx);
            return;
        }
        let sent = self.draft.clone();
        let written = self
            .source
            .replace(SeenDefaults::Read(self.stored.clone()), sent.clone());
        let source = self.source.clone();
        self.saving = true;
        self.conflicted = false;
        cx.spawn(async move |this, cx| {
            let outcome = written.await;
            let fresh = match outcome {
                Err(StorageError::StaleParishDefaults) => Some(source.defaults().await),
                _ => None,
            };
            let _ = this.update(cx, |page, cx| {
                page.saving = false;
                match (outcome, fresh) {
                    (Ok(()), _) => {
                        page.stored = sent;
                        cx.emit(Saved);
                    }
                    (_, Some(fresh)) => page.read_after_conflict(fresh, cx),
                    (Err(error), None) => {
                        eprintln!("ordo: the parish defaults couldn't be saved: {error}");
                        page.failed = true;
                    }
                }
                page.pump(cx);
            });
        })
        .detach();
    }

    /// Shows what is stored now. Text the refused write held stays in its
    /// field, unless the same thing was changed elsewhere.
    fn read_after_conflict(
        &mut self,
        fresh: Result<MassDefaults, StorageError>,
        cx: &mut Context<Self>,
    ) {
        self.conflicted = true;
        let fresh = match fresh {
            Ok(fresh) => fresh,
            Err(error) => {
                self.draft = self.stored.clone();
                self.take(Err(error));
                return;
            }
        };
        let seen = &self.stored;
        let lost = self
            .draft
            .presiders()
            .iter()
            .find(|name| !seen.presiders().contains(name) && !fresh.presiders().contains(name));
        self.restore_add = lost.cloned();
        let location_elsewhere = fresh.location() != seen.location();
        let location_mine = self.location_typed || self.draft.location() != seen.location();
        self.location_typed = location_mine && !location_elsewhere;
        if self
            .renaming
            .as_ref()
            .is_some_and(|name| !fresh.presiders().contains(name))
        {
            self.restore_add = Some(self.rename.value(cx).to_string());
            self.renaming = None;
        }
        self.stored = fresh.clone();
        self.draft = fresh;
        self.location_stale = !self.location_typed;
    }

    fn location_edited(&mut self, cx: &mut Context<Self>) {
        if self.load != Load::Ready {
            return;
        }
        self.location_typed = true;
        self.failed = false;
        self.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(IDLE).await;
            let _ = this.update(cx, |page, cx| page.commit_location(cx));
        }));
        cx.notify();
    }

    fn commit_location(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.location_typed) {
            return;
        }
        self.timer = None;
        let typed = self.location.value(cx);
        let typed = (!typed.trim().is_empty()).then(|| typed.trim());
        // Blank is no location, so the domain has nothing to refuse.
        if self.draft.set_location(typed).is_ok() {
            self.pump(cx);
        }
    }

    /// Lists the name in the add field. A refused one stays there.
    fn add_presider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.load != Load::Ready {
            return;
        }
        let typed = self.add.value(cx);
        match self.draft.add_presider(&typed) {
            Ok(()) => {
                self.add.set_value("", window, cx);
                self.add_refused = None;
                self.failed = false;
                self.pump(cx);
            }
            Err(why) => {
                self.add_refused = Some(refusal(why, &typed));
                cx.notify();
            }
        }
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
        let Some(at) = position(&self.draft, &old).filter(|_| typed.as_ref() != old) else {
            self.renaming = None;
            return;
        };
        match self.draft.rename_presider(at, &typed) {
            Ok(()) => {
                self.renaming = None;
                if let Some(focus) = self.rows.remove(&old) {
                    self.rows.insert(typed.trim().to_owned(), focus);
                }
                self.failed = false;
                self.pump(cx);
            }
            Err(why) => self.rename_refused = Some(refusal(why, &typed)),
        }
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.renaming = None;
        self.rename_refused = None;
        cx.notify();
    }

    fn focus_row(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.row_focus(name, cx);
        window.focus(&focus, cx);
    }

    fn row_focus(&mut self, name: &str, cx: &mut Context<Self>) -> FocusHandle {
        self.rows
            .entry(name.to_owned())
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    /// Changes the list and writes it.
    fn change(
        &mut self,
        change: impl FnOnce(&mut MassDefaults) -> Result<(), MassDefaultsError>,
        cx: &mut Context<Self>,
    ) {
        // A name that is gone, after a read, has nothing to change.
        if change(&mut self.draft).is_ok() {
            self.failed = false;
            self.pump(cx);
        }
    }

    /// Moves `name` one place up or down, and focus with it.
    fn move_presider(
        &mut self,
        name: &str,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = position(&self.draft, name) else {
            return;
        };
        let to = if down { at + 1 } else { at.saturating_sub(1) };
        self.change(|draft| draft.move_presider(at, to), cx);
        self.focus_row(name, window, cx);
    }

    /// Makes `name` the Default Presider, or has none when it already is.
    fn toggle_default(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(at) = position(&self.draft, name) else {
            return;
        };
        let at = (self.draft.default_presider() != Some(name)).then_some(at);
        self.change(|draft| draft.choose_default(at), cx);
    }

    fn remove_presider(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = position(&self.draft, name) else {
            return;
        };
        let was_default = self.draft.default_presider() == Some(name);
        if self.renaming.as_deref() == Some(name) {
            self.cancel_rename(cx);
        }
        self.change(|draft| draft.remove_presider(at), cx);
        let left = self.draft.presiders();
        match left.get(at).or(left.last()).cloned() {
            Some(next) => self.focus_row(&next, window, cx),
            None => self.add.focus(window, cx),
        }
        let page = cx.weak_entity();
        let name = name.to_owned();
        let toast = Toast::confirmation(format!("Removed {name}.")).undo("Undo", move |_, cx| {
            let _ = page.update(cx, |page, cx| page.put_back(&name, at, was_default, cx));
        });
        self.overlays.notify(toast, cx);
    }

    /// Undoes a removal: the name returns to its place, as the default again if
    /// it was.
    fn put_back(&mut self, name: &str, at: usize, was_default: bool, cx: &mut Context<Self>) {
        self.change(
            |draft| {
                draft.add_presider(name)?;
                let last = draft.presiders().len().saturating_sub(1);
                let at = at.min(last);
                draft.move_presider(last, at)?;
                if was_default {
                    draft.choose_default(Some(at))?;
                }
                Ok(())
            },
            cx,
        );
    }

    /// Asks before replacing damaged defaults with empty ones.
    fn ask_to_start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let dialog = Overlay::dialog("Start again?")
            .description("The stored Regular Presiders and Default Mass location are removed. Masses already made don't change.")
            .primary("Start again", move |_, cx| {
                let _ = page.update(cx, |page, cx| page.start_again(cx));
            })
            .secondary("Cancel", |_, _| {});
        self.overlays.open(dialog, window, cx);
    }

    fn start_again(&mut self, cx: &mut Context<Self>) {
        let written = self
            .source
            .replace(SeenDefaults::Damaged, MassDefaults::default());
        self.load = Load::Loading;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = written.await;
            let _ = this.update(cx, |page, cx| {
                match outcome {
                    Ok(()) => {
                        page.take(Ok(MassDefaults::default()));
                        cx.emit(Saved);
                    }
                    Err(error) => {
                        eprintln!("ordo: the parish defaults couldn't be replaced: {error}");
                        page.refresh(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Writes every text still being typed. A refused one stays in its field.
    pub(crate) fn flush(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_location(cx);
        self.commit_rename(cx);
        if !self.add.value(cx).trim().is_empty() {
            self.add_presider(window, cx);
        }
    }

    /// Whether anything typed or changed is not stored.
    pub(crate) fn needs_flush(&self, cx: &gpui::App) -> bool {
        self.saving || self.location_typed || self.unstored(cx)
    }

    fn unstored(&self, cx: &gpui::App) -> bool {
        self.draft != self.stored
            || self
                .renaming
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
        let (tx, rx) = async_channel::bounded(1);
        self.waiters.push(tx);
        self.flush(window, cx);
        self.answer_waiters(cx);
        cx.spawn(async move |_, _| rx.recv().await.unwrap_or(NavigationGuard::Blocked))
    }

    fn answer_waiters(&mut self, cx: &mut Context<Self>) {
        if self.saving || self.waiters.is_empty() {
            return;
        }
        let verdict = if self.unstored(cx) || self.conflicted {
            NavigationGuard::Blocked
        } else {
            NavigationGuard::Proceed
        };
        for waiter in self.waiters.drain(..) {
            waiter.try_send(verdict).ok();
        }
    }

    /// Sends a failed write again.
    pub(crate) fn retry_save(&mut self, cx: &mut Context<Self>) {
        self.failed = false;
        self.conflicted = false;
        self.commit_location(cx);
        self.pump(cx);
    }

    /// Drops everything not stored, for **Leave without saving**.
    pub(crate) fn leave_without_saving(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft = self.stored.clone();
        self.add.set_value("", window, cx);
        self.add_refused = None;
        self.cancel_rename(cx);
        self.location_typed = false;
        self.location_stale = true;
        self.failed = false;
        self.conflicted = false;
        self.timer = None;
    }
}

fn position(defaults: &MassDefaults, name: &str) -> Option<usize> {
    defaults.presiders().iter().position(|each| each == name)
}

/// Why a name was refused, in the operator's words.
fn refusal(why: MassDefaultsError, typed: &str) -> SharedString {
    match why {
        MassDefaultsError::BlankName => "Type a name.".into(),
        MassDefaultsError::DuplicateName => format!("{} is already listed.", typed.trim()).into(),
        MassDefaultsError::UnknownPresider => "That presider is no longer listed.".into(),
    }
}
