//! The Choirs workspace: the permanent list-detail screen of Library → Choirs.
//!
//! One [`ChoirsWorkspace`] entity lives as long as the shell, so the selection,
//! the archived toggle and the list's scroll survive opening an Arrangement
//! from a Choir's repertoire and coming back. The shell hosts the two panes
//! ([`ChoirsWorkspace::render_list`], [`ChoirsWorkspace::render_detail`]) and
//! keeps the chrome.
//!
//! Choirs are optional. Adding one needs only a name, through
//! [`ChoirQuickCreate`], which never creates a second Choir whose name differs
//! only in case or spacing. A Choir's details (short label, preferred
//! languages, private notes) save as the operator types: a
//! `domain::revisions::TextCoalescer` makes an edit due after one idle second
//! or when focus leaves the field, and the header says Saving…, Saved or
//! Couldn't save. The name is saved only on Enter or when its field loses
//! focus (Decision 279). A write that fails is kept until it succeeds or the
//! operator leaves it unsaved. Every write goes through the [`LibraryStore`], which
//! validates, writes off the GPUI thread and only then updates memory.

mod detail;
mod list;
pub mod quick_create;
#[cfg(test)]
pub(crate) mod tests;

use std::{collections::BTreeMap, rc::Rc, time::Duration, time::Instant};

use domain::{identity::ChoirId, revisions::TextCoalescer, song_library::ChoirDraft};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Pixels, Point, SharedString,
    Subscription, Task, Window,
};
use ui::{
    environment::UiEnvironment,
    primitives::field::{FieldEvent, FieldState},
    scroll::Scroll,
};

use super::{
    library::OpenArrangement,
    store::{LibraryEvent, LibraryStore},
};
use crate::edit_session::{NavigationGuard, SaveState};
pub use quick_create::{ChoirQuickCreate, Offer, offer};

/// The editable fields of the selected Choir.
struct Form {
    name: FieldState,
    short_label: FieldState,
    notes: FieldState,
    /// Where a new preferred language is typed before Enter adds it.
    language: FieldState,
    languages: Vec<String>,
}

/// What of one Choir is not stored because its write failed.
#[derive(Default)]
struct Unsaved {
    details: Option<ChoirDraft>,
    name: Option<String>,
}

/// Selection, archived toggle, inline add and details autosave of Library →
/// Choirs.
pub struct ChoirsWorkspace {
    store: Entity<LibraryStore>,
    selected: Option<ChoirId>,
    show_archived: bool,
    quick: Option<Entity<ChoirQuickCreate>>,
    form: Form,
    /// The Choir the form fields currently hold.
    loaded: Option<ChoirId>,
    /// Whether the title is showing its inline name field.
    renaming: bool,
    /// What the name field showed when the rename began. It can differ from
    /// the stored name: the single-line field drops line breaks.
    name_shown: SharedString,
    coalescer: TextCoalescer,
    epoch: Instant,
    /// Saves submitted and not yet answered, across every Choir. The store
    /// queue runs them in order; this only drives the header and the timer.
    outstanding: usize,
    failed: bool,
    /// Failed writes by Choir, so their text survives a change of selection.
    unsaved: BTreeMap<ChoirId, Unsaved>,
    /// Callers of [`Self::request_navigation`] still waiting.
    waiters: Vec<async_channel::Sender<NavigationGuard>>,
    timer: Option<Task<()>>,
    /// Why the last save, archive or restore was refused, shown in the header.
    message: Option<SharedString>,
    /// A refused rename's reason stays through one change of selection, which
    /// is often what ended the rename.
    keep_message: bool,
    title_focus: FocusHandle,
    add_focus: FocusHandle,
    row_focus: FocusHandle,
    /// The Choir whose row carries `row_focus`.
    focus_row: Option<ChoirId>,
    /// Focus to move when the list is next drawn, where a window is at hand.
    focus_next: Option<FocusHandle>,
    list_scroll: Scroll,
    detail_scroll: Scroll,
    restore_scroll: Option<Point<Pixels>>,
    _subscriptions: Vec<Subscription>,
}

impl ChoirsWorkspace {
    /// A workspace over `store`.
    pub fn new(store: Entity<LibraryStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = Form {
            name: FieldState::new(window, cx),
            short_label: FieldState::new(window, cx),
            notes: FieldState::new(window, cx),
            language: FieldState::new(window, cx),
            languages: Vec::new(),
        };
        let mut subscriptions = Vec::new();
        let handle = window.window_handle();
        for (is_name, field) in [
            (true, &form.name),
            (false, &form.short_label),
            (false, &form.notes),
        ] {
            let weak = cx.weak_entity();
            let focus = field.focus_handle(cx);
            subscriptions.push(field.subscribe(cx, move |event, cx| {
                // A window that stops being active (Alt+Tab) reports a blur
                // while the field still holds focus: the name is not finished.
                let away = is_name
                    && handle
                        .update(cx, |_, window, _| focus.is_focused(window))
                        .unwrap_or(false);
                let _ = weak.update(cx, |workspace, cx| {
                    // The name is never autosaved: leaving its field saves it.
                    if !is_name {
                        workspace.field_event(event, cx);
                    } else if event == FieldEvent::FocusLeft && !away {
                        workspace.commit_name(cx);
                    }
                });
            }));
        }
        subscriptions.push(cx.subscribe(&store, |_, _, _: &LibraryEvent, cx| cx.notify()));
        Self {
            store,
            selected: None,
            show_archived: false,
            quick: None,
            form,
            loaded: None,
            renaming: false,
            name_shown: SharedString::default(),
            coalescer: TextCoalescer::new(),
            epoch: cx.background_executor().now(),
            outstanding: 0,
            failed: false,
            unsaved: BTreeMap::new(),
            waiters: Vec::new(),
            timer: None,
            message: None,
            keep_message: false,
            title_focus: cx.focus_handle().tab_stop(true),
            add_focus: cx.focus_handle().tab_stop(true),
            row_focus: cx.focus_handle().tab_stop(true),
            focus_row: None,
            focus_next: None,
            list_scroll: Scroll::new(),
            detail_scroll: Scroll::new(),
            restore_scroll: None,
            _subscriptions: subscriptions,
        }
    }

    /// The store this workspace reads and writes.
    pub fn store(&self) -> &Entity<LibraryStore> {
        &self.store
    }

    /// The selected Choir, if any.
    pub fn selected(&self) -> Option<ChoirId> {
        self.selected
    }

    /// Whether archived Choirs are listed.
    pub fn show_archived(&self) -> bool {
        self.show_archived
    }

    /// The name field of the detail pane, for a test or lab.
    pub fn name_field(&self) -> &FieldState {
        &self.form.name
    }

    /// The short label field.
    pub fn short_label_field(&self) -> &FieldState {
        &self.form.short_label
    }

    /// The private notes field.
    pub fn notes_field(&self) -> &FieldState {
        &self.form.notes
    }

    /// The field a new preferred language is typed into.
    pub fn language_field(&self) -> &FieldState {
        &self.form.language
    }

    /// The inline add-choir block while it is open.
    pub fn quick_create(&self) -> Option<&Entity<ChoirQuickCreate>> {
        self.quick.as_ref()
    }

    /// Where the list is scrolled.
    pub fn list_offset(&self) -> Point<Pixels> {
        self.list_scroll.handle().offset()
    }

    /// Where the details save stands.
    pub fn save_state(&self) -> SaveState {
        if self.failed {
            SaveState::CouldntSave
        } else if self.outstanding > 0 || self.coalescer.is_pending() {
            SaveState::Saving
        } else if !self.unsaved.is_empty() {
            SaveState::CouldntSave
        } else {
            SaveState::Saved
        }
    }

    /// Selects a Choir. Details typed for the previous one are written first.
    pub fn select(&mut self, id: ChoirId, cx: &mut Context<Self>) {
        self.flush_for_departure(cx);
        self.selected = Some(id);
        // An archived Choir is only listed while archived Choirs are shown.
        if self
            .store
            .read(cx)
            .library()
            .choir(id)
            .is_ok_and(|choir| choir.is_archived())
        {
            self.show_archived = true;
        }
        self.renaming = false;
        if !std::mem::take(&mut self.keep_message) {
            self.message = None;
        }
        cx.notify();
    }

    /// Shows or hides archived Choirs.
    pub fn set_show_archived(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_archived = show;
        cx.notify();
    }

    /// Opens the inline add-choir block at the top of the list.
    pub fn begin_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(quick) = &self.quick {
            let field = quick.read(cx).field().clone();
            field.focus(window, cx);
            return;
        }
        let weak = cx.weak_entity();
        let done: quick_create::Done = {
            let weak = weak.clone();
            Rc::new(move |id, cx: &mut App| {
                let _ = weak.update(cx, |workspace, cx| {
                    workspace.quick = None;
                    workspace.focus_row = Some(id);
                    workspace.focus_next = Some(workspace.row_focus.clone());
                    workspace.select(id, cx);
                });
            })
        };
        let cancel: quick_create::Cancel = Rc::new(move |cx: &mut App| {
            let _ = weak.update(cx, |workspace, cx| {
                workspace.quick = None;
                workspace.focus_next = Some(workspace.add_focus.clone());
                cx.notify();
            });
        });
        let store = self.store.clone();
        let quick = cx.new(|cx| ChoirQuickCreate::new(store, done, cancel, window, cx));
        self.quick = Some(watch_quick(quick, cx));
        cx.notify();
    }

    /// Archives the selected Choir.
    pub fn archive_selected(&mut self, cx: &mut Context<Self>) {
        self.change_archive(true, cx);
    }

    /// Restores the selected Choir.
    pub fn restore_selected(&mut self, cx: &mut Context<Self>) {
        self.change_archive(false, cx);
    }

    fn change_archive(&mut self, archive: bool, cx: &mut Context<Self>) {
        let Some(id) = self.selected else { return };
        // Typed details go first; the store runs writes in order, so the edit
        // is written before the Choir is archived and cannot be refused for it.
        self.flush_for_departure(cx);
        self.message = None;
        let task = self.store.update(cx, |store, cx| {
            if archive {
                store.archive_choir(id, cx)
            } else {
                store.restore_choir(id, cx)
            }
        });
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |workspace, cx| {
                if let Err(message) = outcome {
                    workspace.message = Some(message);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Remembers the list position before the shell replaces the screen with
    /// an Arrangement.
    pub fn remember_scroll(&mut self) {
        self.restore_scroll = Some(self.list_scroll.handle().offset());
    }

    /// Adds the language typed in the language field and saves.
    pub fn add_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.form.language.value(cx).trim().to_owned();
        if typed.is_empty() || self.is_read_only(cx) {
            return;
        }
        let key = domain::song_library::match_key(&typed);
        if !self
            .form
            .languages
            .iter()
            .any(|language| domain::song_library::match_key(language) == key)
        {
            self.form.languages.push(typed);
            self.edited(cx);
            self.flush(cx);
        }
        self.form.language.set_value("", window, cx);
        cx.notify();
    }

    /// Removes one preferred language and saves.
    pub fn remove_language(&mut self, at: usize, cx: &mut Context<Self>) {
        if at < self.form.languages.len() && !self.is_read_only(cx) {
            self.form.languages.remove(at);
            self.edited(cx);
            self.flush(cx);
            cx.notify();
        }
    }

    /// Whether the loaded Choir is archived (inspect-only).
    fn is_read_only(&self, cx: &App) -> bool {
        self.loaded
            .and_then(|id| self.store.read(cx).library().choir(id).ok())
            .is_none_or(|choir| choir.is_archived())
    }

    /// Fills the form from the library when the selection changed. Run at the
    /// start of rendering the detail pane, where the window is at hand.
    fn sync_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loaded == self.selected {
            return;
        }
        self.loaded = self.selected;
        let (name, mut label, mut notes, mut languages) = self
            .selected
            .and_then(|id| self.store.read(cx).library().choir(id).ok())
            .map(|choir| {
                (
                    choir.name().to_owned(),
                    choir.short_label().unwrap_or_default().to_owned(),
                    choir.notes().unwrap_or_default().to_owned(),
                    choir.languages().to_vec(),
                )
            })
            .unwrap_or_default();
        // Details that failed to save come back as they were typed.
        if let Some(draft) = self
            .selected
            .and_then(|id| self.unsaved.get(&id)?.details.clone())
        {
            label = draft.short_label.unwrap_or_default();
            notes = draft.notes.unwrap_or_default();
            languages = draft.languages;
        }
        if !self.renaming {
            self.form.name.set_value(name, window, cx);
        }
        self.form.short_label.set_value(label, window, cx);
        self.form.notes.set_value(notes, window, cx);
        self.form.language.set_value("", window, cx);
        self.form.languages = languages;
    }

    fn field_event(&mut self, event: FieldEvent, cx: &mut Context<Self>) {
        match event {
            FieldEvent::Changed => self.edited(cx),
            FieldEvent::FocusLeft => self.flush(cx),
        }
    }

    fn now_ms(&self, cx: &App) -> i64 {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.epoch);
        i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
    }

    /// The operator changed a detail: it becomes due after one idle second.
    fn edited(&mut self, cx: &mut Context<Self>) {
        if self.loaded.is_none() || self.is_read_only(cx) {
            return;
        }
        let now = self.now_ms(cx);
        self.coalescer.edited(now);
        self.failed = false;
        self.message = None;
        self.schedule(cx);
    }

    /// Makes any pending edit due now and writes it.
    fn flush(&mut self, cx: &mut Context<Self>) {
        if self.coalescer.focus_left() {
            self.pump(cx);
        }
    }

    /// Writes the pending edit of the loaded Choir before the form leaves it
    /// (selection change or archive toggle). The draft and its target are
    /// captured now and submitted whatever else is in flight or failed; the
    /// store queue keeps the order. The pending edit is settled only when this
    /// save succeeds, so a failure keeps `Couldn't save` showing.
    fn flush_for_departure(&mut self, cx: &mut Context<Self>) {
        self.commit_name(cx);
        let Some(generation) = self.coalescer.generation() else {
            return;
        };
        let Some(target) = self.loaded else {
            self.coalescer.settle(generation);
            return;
        };
        let draft = self.draft(target, cx);
        if self.outstanding == 0 && self.matches_stored(target, &draft, cx) {
            self.coalescer.settle(generation);
            self.saved_details(target);
            return;
        }
        self.submit(target, draft, Some(generation), true, cx);
    }

    /// Whether the library already holds exactly `draft` for `target`.
    fn matches_stored(&self, target: ChoirId, draft: &ChoirDraft, cx: &App) -> bool {
        self.store
            .read(cx)
            .library()
            .choir(target)
            .is_ok_and(|choir| {
                choir.name() == draft.name
                    && choir.short_label() == draft.short_label.as_deref()
                    && choir.languages() == draft.languages.as_slice()
                    && choir.notes() == draft.notes.as_deref()
            })
    }

    /// Sends one snapshot to the store and tracks it until it answers.
    fn submit(
        &mut self,
        target: ChoirId,
        draft: ChoirDraft,
        generation: Option<domain::revisions::EditGeneration>,
        departing: bool,
        cx: &mut Context<Self>,
    ) {
        self.outstanding += 1;
        let kept = draft.clone();
        let task = self
            .store
            .update(cx, |store, cx| store.edit_choir_details(target, draft, cx));
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |workspace, cx| {
                workspace.outstanding = workspace.outstanding.saturating_sub(1);
                match outcome {
                    Ok(_) => {
                        workspace.failed = false;
                        workspace.saved_details(target);
                        if let Some(generation) = generation {
                            workspace.coalescer.settle(generation);
                        }
                        // The form may have come back to this Choir while the
                        // departing save was in flight; reload what was saved
                        // unless newer typing is waiting.
                        if departing
                            && workspace.loaded == Some(target)
                            && !workspace.coalescer.is_pending()
                        {
                            workspace.loaded = None;
                        }
                    }
                    Err(message) => {
                        workspace.failed = true;
                        workspace.message = Some(message);
                        workspace.unsaved.entry(target).or_default().details = Some(kept);
                    }
                }
                // Typing during the write stays pending and goes next.
                workspace.pump(cx);
                workspace.answer_waiters(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Forgets a failed details write: the stored details are current.
    fn saved_details(&mut self, target: ChoirId) {
        if let Some(unsaved) = self.unsaved.get_mut(&target) {
            unsaved.details = None;
        }
        self.prune();
    }

    fn prune(&mut self) {
        self.unsaved
            .retain(|_, unsaved| unsaved.details.is_some() || unsaved.name.is_some());
    }

    /// Opens the inline name field of the selected Choir on its stored name,
    /// or on the name that failed to save.
    fn begin_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected else { return };
        let pending = self.unsaved.get(&id).and_then(|u| u.name.clone());
        let name = pending.unwrap_or_else(|| {
            let choir = self.store.read(cx).library().choir(id);
            choir.map(|c| c.name().to_owned()).unwrap_or_default()
        });
        self.form.name.set_value(name, window, cx);
        self.name_shown = self.form.name.value(cx);
        self.renaming = true;
        self.message = None;
        self.form.name.focus(window, cx);
        cx.notify();
    }

    /// Ends the inline rename and saves the name. A blank name, or one another
    /// Choir has, leaves the stored name in place. An untouched field writes
    /// nothing, and a failed rename stays pending.
    fn commit_name(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.renaming) {
            return;
        }
        cx.notify();
        let Some(target) = self.loaded else { return };
        if self.is_read_only(cx) {
            return;
        }
        let typed = self.form.name.value(cx).to_string();
        if typed.trim().is_empty() || typed == self.name_shown.as_ref() {
            return;
        }
        let store = self.store.read(cx);
        let unchanged = store
            .library()
            .choir(target)
            .is_ok_and(|choir| choir.name() == typed);
        if unchanged && self.outstanding == 0 {
            if let Some(unsaved) = self.unsaved.get_mut(&target) {
                unsaved.name = None;
            }
            self.prune();
            return;
        }
        match store.check_choir_name(target, &typed) {
            Ok(()) => {
                self.message = None;
                self.submit_name(target, typed, cx);
            }
            Err(why) => {
                let kept = self.store.read(cx).library().choir(target);
                let kept = kept.map(|choir| choir.name()).unwrap_or_default();
                self.message = Some(format!("{kept} keeps its name. {why}").into());
                self.keep_message = true;
            }
        }
    }

    fn submit_name(&mut self, target: ChoirId, name: String, cx: &mut Context<Self>) {
        self.outstanding += 1;
        let task = self
            .store
            .update(cx, |store, cx| store.rename_choir(target, name.clone(), cx));
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |workspace, cx| {
                workspace.outstanding = workspace.outstanding.saturating_sub(1);
                match outcome {
                    Ok(_) => {
                        if let Some(unsaved) = workspace.unsaved.get_mut(&target) {
                            unsaved.name = None;
                        }
                        workspace.prune();
                    }
                    Err(message) => {
                        workspace.message = Some(message);
                        workspace.unsaved.entry(target).or_default().name = Some(name);
                    }
                }
                workspace.pump(cx);
                workspace.answer_waiters(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Whether leaving now could drop something: a rename being typed, a
    /// write pending or in flight, or one that failed.
    pub fn needs_flush(&self) -> bool {
        self.renaming
            || self.outstanding > 0
            || self.coalescer.is_pending()
            || !self.unsaved.is_empty()
    }

    /// The Choirs whose failed writes are still unsaved, by stored name.
    pub fn unsaved_names(&self, cx: &App) -> Vec<String> {
        let library = self.store.read(cx).library();
        self.unsaved
            .keys()
            .filter_map(|id| library.choir(*id).ok())
            .map(|choir| choir.name().to_owned())
            .collect()
    }

    /// Writes what is pending and resolves to `Proceed` once it is stored, or
    /// `Blocked` when a write failed.
    pub fn request_navigation(&mut self, cx: &mut Context<Self>) -> Task<NavigationGuard> {
        let (tx, rx) = async_channel::bounded(1);
        self.waiters.push(tx);
        self.flush_for_departure(cx);
        self.answer_waiters(cx);
        cx.spawn(async move |_, _| rx.recv().await.unwrap_or(NavigationGuard::Blocked))
    }

    fn answer_waiters(&mut self, cx: &mut Context<Self>) {
        if self.waiters.is_empty() {
            return;
        }
        // Typing during the last write goes too.
        if self.outstanding == 0 && self.unsaved.is_empty() && self.coalescer.is_pending() {
            self.flush_for_departure(cx);
        }
        if self.outstanding > 0 {
            return;
        }
        let verdict = if self.unsaved.is_empty() {
            NavigationGuard::Proceed
        } else {
            NavigationGuard::Blocked
        };
        for waiter in self.waiters.drain(..) {
            waiter.try_send(verdict).ok();
        }
    }

    /// Sends every failed write again.
    pub fn retry_save(&mut self, cx: &mut Context<Self>) {
        self.failed = false;
        self.message = None;
        let failed: Vec<_> = self
            .unsaved
            .iter()
            .map(|(id, unsaved)| (*id, unsaved.name.clone(), unsaved.details.clone()))
            .collect();
        for (id, name, details) in failed {
            if let Some(name) = name {
                self.submit_name(id, name, cx);
            }
            if let Some(mut draft) = details {
                let mut generation = None;
                // The loaded form is at least as new as what failed.
                if self.loaded == Some(id) {
                    draft = self.draft(id, cx);
                    generation = self.coalescer.generation();
                }
                self.submit(id, draft, generation, false, cx);
            }
        }
    }

    /// Drops every failed write and reloads the form (only after
    /// [`Self::request_navigation`] resolved to `Blocked`).
    pub fn leave_without_saving(&mut self, cx: &mut Context<Self>) {
        self.unsaved.clear();
        self.failed = false;
        self.message = None;
        if let Some(generation) = self.coalescer.generation() {
            self.coalescer.settle(generation);
        }
        self.renaming = false;
        self.loaded = None;
        cx.notify();
    }

    /// Arms the idle timer when an edit waits and nothing blocks it.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        self.timer = None;
        if !self.failed && self.outstanding == 0 {
            let now = self.now_ms(cx);
            if let Some(due) = self.coalescer.due_in(now) {
                let wait = Duration::from_millis(u64::try_from(due).unwrap_or(0));
                self.timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |workspace, cx| workspace.pump(cx));
                }));
            }
        }
        cx.notify();
    }

    /// The details as a draft: text verbatim, blank optional text absent. The
    /// name is the stored one; the name field saves by itself.
    fn draft(&self, target: ChoirId, cx: &App) -> ChoirDraft {
        let optional = |field: &FieldState| {
            let text = field.value(cx);
            (!text.trim().is_empty()).then(|| text.to_string())
        };
        ChoirDraft {
            name: self
                .store
                .read(cx)
                .library()
                .choir(target)
                .map(|choir| choir.name().to_owned())
                .unwrap_or_default(),
            short_label: optional(&self.form.short_label),
            languages: self.form.languages.clone(),
            notes: optional(&self.form.notes),
        }
    }

    /// Writes the pending edit when it is due and no write is in flight.
    fn pump(&mut self, cx: &mut Context<Self>) {
        self.timer = None;
        let now = self.now_ms(cx);
        if self.outstanding > 0 || self.failed || !self.coalescer.is_due(now) {
            self.schedule(cx);
            return;
        }
        let generation = self.coalescer.generation();
        let settle = |this: &mut Self| {
            if let Some(generation) = generation {
                this.coalescer.settle(generation);
            }
        };
        let Some(target) = self.loaded else {
            settle(self);
            self.schedule(cx);
            return;
        };
        let draft = self.draft(target, cx);
        if self.matches_stored(target, &draft, cx) {
            settle(self);
            self.saved_details(target);
            self.schedule(cx);
            return;
        }
        self.submit(target, draft, generation, false, cx);
    }

    /// The pane the shell hosts in its list region.
    pub fn render_list(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(offset) = self.restore_scroll.take() {
            self.list_scroll.handle().set_offset(offset);
        }
        if let Some(focus) = self.focus_next.take() {
            window.focus(&focus, cx);
        }
        list::render(self, environment, window, cx)
    }

    /// The pane the shell hosts in its viewer region.
    pub fn render_detail(
        &mut self,
        environment: UiEnvironment,
        open: OpenArrangement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.sync_form(window, cx);
        detail::render(self, environment, open, window, cx)
    }

    /// A handler for a control, run against this entity.
    fn act(
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let weak = cx.weak_entity();
        move |window, cx| {
            let _ = weak.update(cx, |workspace, cx| run(workspace, window, cx));
        }
    }
}

/// Makes the workspace redraw whenever its quick-create block changes.
fn watch_quick(
    quick: Entity<ChoirQuickCreate>,
    cx: &mut Context<ChoirsWorkspace>,
) -> Entity<ChoirQuickCreate> {
    cx.observe(&quick, |_, _, cx| cx.notify()).detach();
    quick
}
