//! The Arrangement details panel (MVP-PLAN 6.15): one slideover that creates
//! an Arrangement of a Song (**New Arrangement**) or edits the details of an
//! existing one (**Arrangement details**).
//!
//! [`ArrangementDetailsPanel`] is an entity the opener keeps while the panel is
//! open. It draws a slideover over the screen beneath it, so the workspace's
//! query, filters, selection and scroll are untouched. Everything the operator
//! changes is staged in the panel; nothing is stored until the primary action,
//! except a Choir created from the Choir picker, which is saved at once and
//! stays saved if the Arrangement is cancelled.
//!
//! The panel decides nothing about the screens: it closes its own surface when
//! a write stood and reports an [`Outcome`], and the opener navigates.

mod form;
mod pickers;
#[cfg(test)]
pub(crate) mod tests;

use std::rc::Rc;

use domain::{
    identity::{ArrangementId, ChoirId, SongId},
    song_library::{ArrangementDetails, ChoirDraft},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, IntoElement, SharedString,
    Subscription, Task, Window,
};
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, OverlayHost, Toast},
    primitives::{
        Availability,
        field::{FieldEvent, FieldState},
        text_area::{TextAreaEvent, TextAreaState},
    },
};

use crate::songs::store::LibraryStore;

pub use form::build_details;
pub(crate) use form::{chip, chip_row};

/// What the panel is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    /// A new Arrangement of this Song.
    New(SongId),
    /// The details of this Arrangement.
    Edit(ArrangementId),
}

/// What the operator decided. The panel has already closed its surface when
/// it reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// A new Arrangement was created.
    Created(ArrangementId),
    /// An Arrangement's details were saved (or left as they were).
    Saved(ArrangementId),
    /// The stored Arrangement was duplicated; this is the copy.
    Duplicated(ArrangementId),
}

/// Called with the outcome, from outside any entity update.
pub type Report = Rc<dyn Fn(Outcome, &mut Window, &mut App)>;
/// Called when the panel's surface has gone, however it was dismissed.
pub type Closed = Rc<dyn Fn(&mut App)>;

/// Which search is open under its chips.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Picker {
    /// The built-in language list.
    Language,
    /// Active Choirs, with a create row.
    Choir,
}

/// The staged details form.
pub struct ArrangementDetailsPanel {
    store: Entity<LibraryStore>,
    host: OverlayHost,
    mode: Mode,
    title: FieldState,
    translator: FieldState,
    notes: TextAreaState,
    /// The stored title, translator and notes, each beside what its field
    /// showed when the panel opened.
    opened: [(String, Option<String>); 3],
    language_search: FieldState,
    choir_search: FieldState,
    languages: Vec<String>,
    /// Languages picked from the search during this edit, or held by the
    /// Arrangement when it opened, kept as chips even after they are switched
    /// off.
    offered: Vec<String>,
    choirs: Vec<ChoirId>,
    /// The Choirs the Arrangement held when the panel opened (Edit), kept as
    /// chips even when archived or switched off.
    held_choirs: Vec<ChoirId>,
    occasions: Vec<String>,
    picker: Option<Picker>,
    active: usize,
    /// Set when an arrow key moved the highlight, to bring it into view.
    reveal_active: bool,
    add_language_focus: FocusHandle,
    add_choir_focus: FocusHandle,
    /// Set once the primary action was tried, so the language error shows.
    tried: bool,
    /// The name of the Choir created from the picker, for its note.
    made: Option<String>,
    /// A failed write: what failed, and the store's reason.
    error: Option<(SharedString, SharedString)>,
    busy: bool,
    creating_choir: bool,
    dismissed: bool,
    /// Set when the language error should be scrolled into view.
    reveal_error: bool,
    choir_task: Option<Task<()>>,
    report: Report,
    _subscriptions: Vec<Subscription>,
}

impl ArrangementDetailsPanel {
    /// Opens the panel for a new Arrangement of `song`.
    pub fn open_new(
        store: Entity<LibraryStore>,
        song: SongId,
        host: OverlayHost,
        report: Report,
        closed: Closed,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        Self::open(store, Mode::New(song), host, report, closed, window, cx)
    }

    /// Opens the panel on the details of `arrangement`.
    pub fn open_edit(
        store: Entity<LibraryStore>,
        arrangement: ArrangementId,
        host: OverlayHost,
        report: Report,
        closed: Closed,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        Self::open(
            store,
            Mode::Edit(arrangement),
            host,
            report,
            closed,
            window,
            cx,
        )
    }

    fn open(
        store: Entity<LibraryStore>,
        mode: Mode,
        host: OverlayHost,
        report: Report,
        closed: Closed,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let panel = cx.new(|cx| Self::new(store, mode, host.clone(), report, window, cx));
        let edit = matches!(mode, Mode::Edit(_));
        let body = panel.clone();
        let gate = panel.clone();
        let submit = panel.clone();
        let close = panel.clone();
        let (title, primary) = if edit {
            (form::EDIT_TITLE, form::SAVE)
        } else {
            (form::NEW_TITLE, form::CREATE)
        };
        let header = Self::header_line(panel.read(cx).store.read(cx).library(), mode);
        let mut overlay = Overlay::slideover(title)
            .description(header)
            .body(move |environment, window, cx| {
                body.update(cx, |panel, cx| panel.render_form(environment, window, cx))
            })
            .primary_gated(
                primary,
                move |cx| gate.read(cx).primary_availability(),
                move |window, cx| {
                    submit.update(cx, |panel, cx| panel.submit(window, cx));
                },
            )
            .secondary("Cancel", |_, _| {})
            .on_close(move |_, cx| {
                close.update(cx, |panel, _| panel.dismiss());
                closed(cx);
            });
        if edit {
            let gate = panel.clone();
            let duplicate = panel.clone();
            overlay = overlay.leading_gated(
                form::DUPLICATE,
                move |cx| gate.read(cx).duplicate_availability(cx),
                move |window, cx| {
                    duplicate.update(cx, |panel, cx| panel.duplicate(window, cx));
                },
            );
        }
        host.open(overlay, window, cx);
        let first = panel.read(cx).title.clone();
        first.focus(window, cx);
        panel
    }

    /// The line under the title: the Song's title, then (Edit) the
    /// Arrangement's label.
    fn header_line(library: &domain::song_library::SongLibrary, mode: Mode) -> String {
        let title_of = |song| {
            library
                .song(song)
                .map(|song| song.title().to_owned())
                .unwrap_or_default()
        };
        match mode {
            Mode::New(song) => title_of(song),
            Mode::Edit(id) => {
                let song = library
                    .arrangement(id)
                    .map(|arrangement| title_of(arrangement.song()))
                    .unwrap_or_default();
                match library.arrangement_label(id) {
                    Ok(label) => format!("{song} \u{b7} {label}"),
                    Err(_) => song,
                }
            }
        }
    }

    fn new(
        store: Entity<LibraryStore>,
        mode: Mode,
        host: OverlayHost,
        report: Report,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let fields = [
            FieldState::new(window, cx),
            FieldState::new(window, cx),
            FieldState::new(window, cx),
            FieldState::new(window, cx),
        ];
        let notes = TextAreaState::new(window, cx);
        let mut subscriptions = Vec::new();
        for field in &fields {
            let weak = cx.weak_entity();
            subscriptions.push(field.subscribe(cx, move |event, cx| {
                if event == FieldEvent::Changed {
                    let _ = weak.update(cx, |panel, cx| {
                        panel.error = None;
                        panel.active = 0;
                        cx.notify();
                    });
                }
            }));
        }
        let weak = cx.weak_entity();
        subscriptions.push(notes.subscribe(cx, move |event, cx| {
            if event == TextAreaEvent::Changed {
                let _ = weak.update(cx, |panel, cx| {
                    panel.error = None;
                    cx.notify();
                });
            }
        }));
        subscriptions.push(cx.observe(&store, |_, _, cx| cx.notify()));
        let [title, translator, language_search, choir_search] = fields;
        let mut panel = Self {
            store,
            host,
            mode,
            title,
            translator,
            notes,
            opened: Default::default(),
            language_search,
            choir_search,
            languages: Vec::new(),
            offered: Vec::new(),
            choirs: Vec::new(),
            held_choirs: Vec::new(),
            occasions: Vec::new(),
            picker: None,
            active: 0,
            reveal_active: false,
            add_language_focus: cx.focus_handle().tab_stop(true),
            add_choir_focus: cx.focus_handle().tab_stop(true),
            tried: false,
            made: None,
            error: None,
            busy: false,
            creating_choir: false,
            dismissed: false,
            reveal_error: false,
            choir_task: None,
            report,
            _subscriptions: subscriptions,
        };
        if let Mode::Edit(id) = mode {
            let stored = panel
                .store
                .read(cx)
                .library()
                .arrangement(id)
                .ok()
                .map(domain::song_library::Arrangement::details);
            if let Some(details) = stored {
                let title = details.title.clone().unwrap_or_default();
                panel.title.set_value(title, window, cx);
                let translator = details.rendition_attribution.clone().unwrap_or_default();
                panel.translator.set_value(translator, window, cx);
                let notes = details.notes.clone().unwrap_or_default();
                panel.notes.set_value(notes, window, cx);
                panel.opened = [
                    (panel.title.value(cx).to_string(), details.title),
                    (
                        panel.translator.value(cx).to_string(),
                        details.rendition_attribution,
                    ),
                    (panel.notes.value(cx).to_string(), details.notes),
                ];
                // What the Arrangement holds stays a chip while it is edited,
                // so switching one off can be undone.
                panel.offered.clone_from(&details.languages);
                panel.languages = details.languages;
                panel.held_choirs.clone_from(&details.choirs);
                panel.choirs = details.choirs;
                panel.occasions = details.occasions;
            }
        }
        panel
    }

    /// What the panel is for.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The Display title field.
    pub fn title_field(&self) -> &FieldState {
        &self.title
    }

    /// The Translator or adapter field.
    pub fn translator_field(&self) -> &FieldState {
        &self.translator
    }

    /// The Source and rights notes field.
    pub fn notes_field(&self) -> &TextAreaState {
        &self.notes
    }

    /// The staged languages, in authored order.
    pub fn languages(&self) -> &[String] {
        &self.languages
    }

    /// The staged Choirs.
    pub fn choirs(&self) -> &[ChoirId] {
        &self.choirs
    }

    /// The staged occasions.
    pub fn occasions(&self) -> &[String] {
        &self.occasions
    }

    /// The open picker, if any.
    pub fn picker(&self) -> Option<Picker> {
        self.picker
    }

    /// Whether a write is in flight.
    pub fn busy(&self) -> bool {
        self.busy
    }

    /// The reason the last write failed, while it is shown.
    pub fn error(&self) -> Option<&SharedString> {
        self.error.as_ref().map(|(_, reason)| reason)
    }

    /// The staged details: what the primary action would commit.
    pub fn details(&self, cx: &App) -> ArrangementDetails {
        let mut details = build_details(
            &self.title.value(cx),
            &self.languages,
            &self.choirs,
            &self.translator.value(cx),
            &self.occasions,
            &self.notes.value(cx),
        );
        // A text the operator did not change goes back as stored: a field can
        // show less than it holds (a single line drops line breaks).
        let now = [
            self.title.value(cx),
            self.translator.value(cx),
            self.notes.value(cx),
        ];
        let slots = [
            &mut details.title,
            &mut details.rendition_attribution,
            &mut details.notes,
        ];
        for ((slot, now), (shown, stored)) in slots.into_iter().zip(now).zip(&self.opened) {
            if now.as_ref() == shown {
                slot.clone_from(stored);
            }
        }
        details
    }

    /// The Choir names, in label order, when the STORED Arrangement is shared
    /// by more than one Choir (Edit only).
    pub fn shared_notice(&self, cx: &App) -> Option<Vec<String>> {
        let Mode::Edit(id) = self.mode else {
            return None;
        };
        let library = self.store.read(cx).library();
        let stored: Vec<ChoirId> = library
            .arrangement(id)
            .ok()?
            .choirs()
            .iter()
            .copied()
            .collect();
        (stored.len() > 1).then(|| form::choir_names_in_label_order(library, &stored))
    }

    /// Switches a language on or off.
    pub fn toggle_language(&mut self, name: &str, cx: &mut Context<Self>) {
        match self
            .languages
            .iter()
            .position(|staged| form::same_language(staged, name))
        {
            Some(at) => {
                self.languages.remove(at);
            }
            None => self.languages.push(name.to_owned()),
        }
        self.error = None;
        cx.notify();
    }

    /// Switches a Choir on or off.
    pub fn toggle_choir(&mut self, id: ChoirId, cx: &mut Context<Self>) {
        match self.choirs.iter().position(|staged| *staged == id) {
            Some(at) => {
                self.choirs.remove(at);
            }
            None => self.choirs.push(id),
        }
        self.error = None;
        cx.notify();
    }

    /// Switches an occasion on or off.
    pub fn toggle_occasion(&mut self, name: &str, cx: &mut Context<Self>) {
        match self.occasions.iter().position(|staged| staged == name) {
            Some(at) => {
                self.occasions.remove(at);
            }
            None => self.occasions.push(name.to_owned()),
        }
        self.error = None;
        cx.notify();
    }

    /// Saves a name-only Choir at once and stages it. The Arrangement stays
    /// unsaved; the Choir stays saved if the panel is cancelled.
    pub(super) fn create_choir(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.creating_choir || self.busy {
            return;
        }
        self.creating_choir = true;
        let name = name.trim().to_owned();
        let draft = ChoirDraft::named(name.clone());
        let task = self
            .store
            .update(cx, |store, cx| store.create_choir(draft, cx));
        let panel = cx.weak_entity();
        self.choir_task = Some(window.spawn(cx, async move |cx| {
            let outcome = task.await;
            cx.update(|window, cx| {
                let _ = panel.update(cx, |panel, cx| {
                    panel.creating_choir = false;
                    match outcome {
                        Ok(id) => {
                            if !panel.dismissed {
                                panel.choirs.push(id);
                                panel.made = Some(name);
                                panel.close_picker(window, cx);
                            }
                        }
                        Err(message) => {
                            panel.error = Some((form::FAILED_CHOIR.into(), message));
                        }
                    }
                    cx.notify();
                });
            })
            .ok();
        }));
    }

    /// Stores the staged details through the store's write queue. With no
    /// language it only shows the error. On failure the panel stays open with
    /// its form and says why. Does nothing while a write is in flight.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.primary_availability().is_available() {
            return;
        }
        if self.languages.is_empty() {
            self.tried = true;
            self.reveal_error = true;
            self.add_language_focus.focus(window, cx);
            cx.notify();
            return;
        }
        let details = self.details(cx);
        match self.mode {
            Mode::New(song) => {
                let task = self
                    .store
                    .update(cx, |store, cx| store.create_arrangement(song, details, cx));
                self.run(
                    task,
                    form::FAILED_CREATE,
                    Outcome::Created,
                    false,
                    window,
                    cx,
                );
            }
            Mode::Edit(id) => {
                let unchanged = self
                    .store
                    .read(cx)
                    .library()
                    .arrangement(id)
                    .is_ok_and(|stored| stored.details().same_as(&details));
                if unchanged {
                    // Nothing to store: just let go, with no toast.
                    self.run(
                        Task::ready(Ok(id)),
                        form::FAILED_SAVE,
                        Outcome::Saved,
                        false,
                        window,
                        cx,
                    );
                    return;
                }
                let task = self.store.update(cx, |store, cx| {
                    store.save_arrangement_details(id, details, cx)
                });
                self.run(task, form::FAILED_SAVE, Outcome::Saved, true, window, cx);
            }
        }
    }

    /// Whether the primary action can run: not while the Arrangement is being
    /// written, nor while a Choir the operator just made is still being saved
    /// (the Arrangement would be stored without it).
    fn primary_availability(&self) -> Availability {
        if self.busy {
            Availability::unavailable(form::BUSY_REASON)
        } else if self.creating_choir {
            Availability::unavailable(form::CHOIR_BUSY_REASON)
        } else {
            Availability::Available
        }
    }

    /// Whether Duplicate can run: not while a write is in flight, and not for
    /// an Arrangement STORED with no language, since a copy is a creation and
    /// the domain refuses one without a language (T2.6 plan decision 7).
    /// Staging a language does not unblock it: Duplicate copies what is stored.
    pub fn duplicate_availability(&self, cx: &App) -> Availability {
        let working = self.primary_availability();
        if !working.is_available() {
            return working;
        }
        let Mode::Edit(id) = self.mode else {
            return Availability::Disabled;
        };
        let languageless = self
            .store
            .read(cx)
            .library()
            .arrangement(id)
            .is_ok_and(|arrangement| arrangement.languages().is_empty());
        if languageless {
            Availability::unavailable(form::DUPLICATE_NO_LANGUAGE_REASON)
        } else {
            Availability::Available
        }
    }

    /// Duplicates the STORED Arrangement (not the staged edit), closes the
    /// panel and reports the copy.
    pub fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Mode::Edit(id) = self.mode else {
            return;
        };
        if !self.duplicate_availability(cx).is_available() {
            return;
        }
        let task = self
            .store
            .update(cx, |store, cx| store.duplicate_arrangement(id, cx));
        self.run(
            task,
            form::FAILED_DUPLICATE,
            Outcome::Duplicated,
            false,
            window,
            cx,
        );
    }

    fn run(
        &mut self,
        task: Task<Result<ArrangementId, SharedString>>,
        failed: &'static str,
        outcome: fn(ArrangementId) -> Outcome,
        toast: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.error = None;
        let panel = cx.weak_entity();
        let report = self.report.clone();
        let host = self.host.clone();
        let own = self.surface_title();
        // The store finishes the write whether or not the panel is still open,
        // so the reply is awaited either way: a panel the operator cancelled
        // still says what happened.
        window
            .spawn(cx, async move |cx| {
                let result = task.await;
                cx.update(|window, cx| {
                    let open = panel.upgrade().filter(|panel| !panel.read(cx).dismissed);
                    let Some(panel) = open else {
                        match result.map(outcome) {
                            Ok(Outcome::Created(_)) => {
                                host.notify(Toast::confirmation(form::CREATED_TOAST), cx);
                            }
                            Ok(Outcome::Duplicated(_)) => {
                                host.notify(Toast::confirmation(form::DUPLICATED_TOAST), cx);
                            }
                            Ok(Outcome::Saved(_)) if toast => {
                                host.notify(Toast::confirmation(form::SAVED_TOAST), cx);
                            }
                            Ok(Outcome::Saved(_)) => {}
                            Err(reason) => {
                                host.notify(Toast::failure(format!("{failed}. {reason}")), cx)
                            }
                        }
                        return;
                    };
                    let done = panel.update(cx, |panel, cx| {
                        panel.busy = false;
                        cx.notify();
                        match result {
                            Ok(id) => Some(id),
                            Err(message) => {
                                panel.error = Some((failed.into(), message));
                                None
                            }
                        }
                    });
                    if let Some(id) = done {
                        // Outside the panel's own update: closing runs its on_close.
                        if host.top(cx).is_some_and(|top| top == own) {
                            host.close_top(window, cx);
                        }
                        if toast {
                            host.notify(Toast::confirmation(form::SAVED_TOAST), cx);
                        }
                        report(outcome(id), window, cx);
                    }
                })
                .ok();
            })
            .detach();
        cx.notify();
    }

    /// The title of the panel's own surface, which is how it finds it on the
    /// host: a surface another part of the app stacked above it is not the
    /// panel's to close.
    fn surface_title(&self) -> &'static str {
        if matches!(self.mode, Mode::Edit(_)) {
            form::EDIT_TITLE
        } else {
            form::NEW_TITLE
        }
    }

    /// The panel's surface has gone: an in-flight write reports by toast.
    fn dismiss(&mut self) {
        self.dismissed = true;
    }

    fn render_form(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        form::render(self, environment, window, cx).into_any_element()
    }
}
