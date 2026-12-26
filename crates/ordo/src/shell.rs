//! Ordo's production Preparation shell.
//!
//! Application workflow lives here rather than in `ui`: the crate below owns
//! reusable primitives, the region registry, and the one overlay layer, and
//! this view is the first thing to compose them into a workspace an operator
//! navigates. `ui-lab` composes the same primitives its own way.
//!
//! **What belongs here is chrome, not content.** The shell owns the rail, the
//! workspace header, the region registration, the one overlay layer, the
//! Interface preferences, and the frame a focused editor is hosted in. It does
//! not own screens. A destination's screens are its own top-level module —
//! `masses/`, `songs/`, `library/`, `themes/`, `transfer/`, `settings/`,
//! `diagnostics/`, `help/`, and `presenter/`, each split by screen the way
//! `MILESTONES.md`'s **Changes:** paths name them — and a focused editor
//! belongs to the entity it edits (`masses/planner/`, `songs/lyrics/`,
//! `themes/editor/`), not to the frame that hosts it. Presenter Mode is a
//! different window with a different region cycle and is not a shell screen at
//! all. Without that rule this file grows once per feature; with it, it stops
//! at the chrome.

pub mod fixtures;
mod library_pages;
mod presenter_mode;
pub(crate) mod quit;
pub mod rail;

use std::{cell::Cell, mem, rc::Rc, time::Instant};

use domain::{
    identity::{ArrangementId, MassItemId, SectionId},
    mass_planning::LinkedEntry,
    song_library::{LifecycleAction, SongLibrary, arrangement_lifecycle_actions},
};
use fixtures::rows;
use gpui::{
    AnyElement, App, Context, Entity, EntityId, FocusHandle, Focusable, IntoElement, ParentElement,
    Render, SharedString, Styled, Subscription, Task, Window, actions, div, prelude::*, px, rgb,
};
use library_pages::{LibraryPage, LibraryPages};
use rail::Destination;

#[cfg(test)]
use crate::library::{
    browser::Source, general_presentations::Presentations, responses_prayers::Responses,
};
#[cfg(test)]
use crate::masses::index::{Clock, MassesSource};
#[cfg(test)]
use crate::masses::templates::store::TemplateSource;
#[cfg(test)]
use crate::themes::library::store::ThemeLibrarySource;
use crate::{
    commands::registry::{EDIT_SESSION_CONTEXT, Redo, Undo},
    diagnostics::{self, PerformanceState},
    edit_session::{NavigationGuard, SaveState},
    history::{AfterRestore, HistoryTarget, choir_list, open_history},
    library::{
        general_presentations::{self, PresentationsBrowser},
        responses_prayers::{self, ResponsesBrowser},
    },
    masses::{
        index::{self as masses_index, LibraryPlace, MassesEvent, MassesIndex, ThemeChooser},
        leaving::LeaveGuard as _,
        readiness::ReadinessStore,
        templates::TemplateLibrary,
    },
    output::{CongregationOutput, CursorLocator},
    performance::{BenchConfig, ProcessSampler, run_presenter_bench},
    presenter::PresenterView,
    settings::{
        self,
        pages::{Page, Pages},
        parish::{self, ParishPage, ParishSource},
    },
    songs::{
        ArrangementDetailsPanel, ChoirsWorkspace, LibraryStore, SongsEvent, SongsWorkspace,
        arrangement_details,
        import_review::{
            FilePicker, ImportReview, ImportReviewEvent, MarkdownDraftEvent, MarkdownDraftView,
        },
        lifecycle::{
            self, AfterLifecycle, LifecycleOutcome, LifecycleTarget, confirm_archive, restore,
            review_deletion,
        },
        lyrics::{ArrangementEditor, TaskTab},
    },
    themes::library::ThemeLibrary,
};
use ui::{
    DecreaseInterfaceScale, IncreaseInterfaceScale, ResetInterfaceScale,
    accessibility::RegionRegistry,
    assets,
    environment::{EnvironmentChange, PreparationAppearance, UiEnvironment, UiPreferences},
    motion::Track,
    overlay::{Overlay, OverlayHost, Toast},
    primitives::{
        Availability,
        button::{Button, Tone},
        list::{self, Badge, ListRow},
        selection::{Choice, SelectionState, Tabs},
    },
    resolved_appearance,
    scroll::Scroll,
    tokens,
};

actions!(
    ordo_shell,
    [
        OpenSongs,
        UseSystemAppearance,
        UseLightAppearance,
        UseDarkAppearance,
        EnterPresenter,
        LeavePresenter,
        NewCelebration
    ]
);

/// The regions `DESIGN.md` names for a Preparation workspace, in reading order.
/// The Primary list is absent for a single-surface destination and while a
/// focused editor owns the screen, which is exactly what the `F6` cycle skips.
const GLOBAL_NAVIGATION: &str = "Global navigation";
const WORKSPACE_ACTIONS: &str = "Workspace actions";
/// The toast that explains why History did not open after a failed save.
const HISTORY_BLOCKED: &str =
    "Couldn\u{2019}t save, so History didn\u{2019}t open. Retry save first.";
pub(crate) const PRIMARY_LIST: &str = "Primary list";
/// The toast after an approved import (Decision 26).
const IMPORTED_TOAST: &str = "Imported the approved changes in one update.";
/// Under this logical workspace width, the width left at the Interface scale,
/// a header's tabs take their own row and the backup reminder shows its icon
/// alone (Decision 302).
const NARROW_WORKSPACE: f32 = 1000.0;
/// The widest a header button grows that can say why it can't be used, so the
/// reason wraps and **Present** stays in the window. It holds their labels.
const HEADER_ACTION_WIDTH: f32 = 220.0;
/// **Edit selected theme** found the Theme gone or archived.
const THEME_NOT_OPENED: &str = "This Theme can\u{2019}t be opened now. Try again.";
/// How far a new rail destination rises, and a new tab view slides, as it
/// enters (Decision 301).
const PAGE_RISE: f32 = 12.0;
const PAGE_SLIDE: f32 = 24.0;

/// The last navigation change, which decides how the content enters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PageChange {
    Destination,
    /// A tab change: the new index while recording, then `1` for a move
    /// towards the trailing end and `0` towards the leading one.
    Tab(usize),
}
pub(crate) const MAIN_EDITOR: &str = "Main editor";
/// The save dialog's title and description. The store's own message is never
/// shown, only this.
pub(crate) const SAVE_GUARD_TITLE: &str = "Couldn\u{2019}t save";
pub(crate) const SAVE_GUARD_DESCRIPTION: &str =
    "Leaving now would lose the changes that aren\u{2019}t saved.";
/// The Arrangement editor's Inspector pane.
pub(crate) const INSPECTOR: &str = "Inspector";
/// An editor page's own bar, above its panes.
pub(crate) const EDITOR_ACTIONS: &str = "Editor actions";
/// The narrowest main editor, before the Interface scale, that still reads as
/// an editor beside the sections list and the Inspector.
const MAIN_EDITOR_MIN_WIDTH: f32 = 520.0;
/// The Inspector pane's width, before the Interface scale.
const INSPECTOR_WIDTH: f32 = 300.0;

/// What a guarded navigation does once the editor's content is durable (or the
/// operator chose to leave without saving).
type Continuation = Rc<dyn Fn(&mut ShellView, &mut Window, &mut Context<ShellView>)>;
/// A step of quitting.
type QuitStep = fn(&mut ShellView, &mut Window, &mut Context<ShellView>);

/// The list column's own logical width, `DESIGN.md`'s minimum for a primary
/// list plus the inset its rows carry.
pub(crate) const LIST_WIDTH: f32 = 280.0;
/// The Settings page list holds short names, so it is narrower and leaves the
/// page room at 200% text.
const SETTINGS_LIST_WIDTH: f32 = 200.0;
/// The Library view that lists Choirs; its name is the one `rail` lists.
const CHOIRS_VIEW: &str = "Choirs";

/// Whether the startup journal check is still running (T1.7d). Present waits
/// for it so a recovery found a moment late can never race a manual entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartupCheck {
    /// No check is running: shells built without the runtime, and every shell
    /// once the check answered or timed out.
    Done,
    /// Waiting for the journal worker. `slow` is set once the wait passes the
    /// point where the Present button says so.
    Pending { slow: bool },
}

impl StartupCheck {
    fn is_pending(self) -> bool {
        matches!(self, Self::Pending { .. })
    }
}

/// The Theme Library over the database `store` holds, and what redraws the
/// shell with it.
fn theme_library(
    store: &Entity<LibraryStore>,
    overlays: &OverlayHost,
    cx: &mut Context<ShellView>,
) -> (Entity<ThemeLibrary>, Subscription) {
    let source = Rc::new(store.read(cx).storage_slot());
    let overlays = overlays.clone();
    let themes = cx.new(|cx| ThemeLibrary::new(source, store, overlays, cx));
    let observer = cx.observe(&themes, |_, _, cx| cx.notify());
    (themes, observer)
}

/// Library → Responses & Prayers over `source`, and what redraws the shell
/// with it.
fn prayers_browser(
    source: Rc<dyn crate::library::browser::Source<responses_prayers::Responses>>,
    store: &Entity<LibraryStore>,
    overlays: &OverlayHost,
    window: &mut Window,
    cx: &mut Context<ShellView>,
) -> (Entity<ResponsesBrowser>, Subscription) {
    let overlays = overlays.clone();
    let prayers = cx.new(|cx| ResponsesBrowser::new(source, store, overlays, window, cx));
    let observer = cx.observe(&prayers, |_, _, cx| cx.notify());
    (prayers, observer)
}

/// Library → General Presentations over `source`, and what redraws the shell
/// with it.
fn presentations_browser(
    source: Rc<dyn crate::library::browser::Source<general_presentations::Presentations>>,
    store: &Entity<LibraryStore>,
    overlays: &OverlayHost,
    window: &mut Window,
    cx: &mut Context<ShellView>,
) -> (Entity<PresentationsBrowser>, Subscription) {
    let overlays = overlays.clone();
    let presentations = cx.new(|cx| PresentationsBrowser::new(source, store, overlays, window, cx));
    let observer = cx.observe(&presentations, |_, _, cx| cx.notify());
    (presentations, observer)
}

/// Masses → Templates over the database `store` holds, and what redraws the
/// shell with it.
fn template_library(
    store: &Entity<LibraryStore>,
    overlays: &OverlayHost,
    cx: &mut Context<ShellView>,
) -> (Entity<TemplateLibrary>, Subscription) {
    let source = Rc::new(store.read(cx).storage_slot());
    let overlays = overlays.clone();
    let templates = cx.new(|cx| TemplateLibrary::new(source, store, overlays, cx));
    let observer = cx.observe(&templates, |_, _, cx| cx.notify());
    (templates, observer)
}

/// How ready the Masses in the database `store` holds are.
fn readiness_store(
    store: &Entity<LibraryStore>,
    cx: &mut Context<ShellView>,
) -> Entity<ReadinessStore> {
    let source = Rc::new(store.read(cx).storage_slot());
    cx.new(|_| ReadinessStore::new(source))
}

/// Masses → Upcoming, History and Archive over the database `store` holds, and
/// what redraws the shell with it and shows the list a save asks for.
fn masses_index(
    source: Rc<dyn masses_index::MassesSource>,
    clock: Rc<dyn masses_index::Clock>,
    store: &Entity<LibraryStore>,
    readiness: &Entity<ReadinessStore>,
    overlays: &OverlayHost,
    window: &mut Window,
    cx: &mut Context<ShellView>,
) -> (Entity<MassesIndex>, Subscription) {
    let overlays = overlays.clone();
    let masses =
        cx.new(|cx| MassesIndex::new(source, clock, store, readiness, overlays, window, cx));
    let observer = cx.observe(&masses, |_, _, cx| cx.notify());
    let asked = cx.subscribe_in(
        &masses,
        window,
        |shell, _, event: &MassesEvent, window, cx| {
            match event {
                MassesEvent::Show(tab) if shell.destination == Destination::Masses => {
                    shell.show_view(tab.name(), cx);
                }
                MassesEvent::Show(_) => {}
                // The list and a Mass's page are different pages.
                MassesEvent::Opened | MassesEvent::Closed => {
                    shell.change_page(PageChange::Destination, cx);
                    cx.notify();
                }
                MassesEvent::OpenEntry(entry, item) => {
                    let way = Some((*entry, *item));
                    shell.open_toward(Destination::Library, way, false, window, cx);
                }
                MassesEvent::EditTheme(chooser) => shell.edit_mass_theme(chooser, window, cx),
            }
        },
    );
    (masses, Subscription::join(observer, asked))
}

fn parish_page(
    source: Rc<dyn ParishSource>,
    store: &Entity<LibraryStore>,
    overlays: &OverlayHost,
    window: &mut Window,
    cx: &mut Context<ShellView>,
) -> (Entity<ParishPage>, Subscription) {
    let overlays = overlays.clone();
    let page = cx.new(|cx| ParishPage::new(source, store, overlays, window, cx));
    let observer = cx.observe(&page, |_, _, cx| cx.notify());
    // Add Mass copies the defaults, so the lists read them again.
    let saved = cx.subscribe(&page, |shell, _, _: &parish::Saved, cx| {
        shell.masses.update(cx, |masses, cx| masses.read_again(cx));
    });
    let choirs = cx.subscribe_in(
        &page,
        window,
        |shell, _, _: &parish::ManageChoirs, window, cx| {
            shell.open(Destination::Library, window, cx);
            // A question on the way out may keep the page.
            if shell.destination == Destination::Library {
                shell.show_view(CHOIRS_VIEW, cx);
            }
        },
    );
    let asked = Subscription::join(saved, choirs);
    (page, Subscription::join(observer, asked))
}

/// A full-workspace frame over the screen the operator left: no rail and no
/// header, rising from the bottom like a Theme opened for editing (DESIGN 731).
enum Focused {
    /// Review Song import over a staged batch.
    ImportReview(Entity<ImportReview>),
    /// A Markdown or text song opened as an unsaved draft.
    MarkdownDraft(Entity<MarkdownDraftView>),
}

/// The Preparation shell: the rail, the current destination's local views, its
/// list and viewer, and the one overlay layer.
pub struct ShellView {
    build_identity: &'static str,
    destination: Destination,
    /// Local view state per destination that has tabs, owned by the view so a
    /// local selection survives leaving the destination and coming back —
    /// window-keyed state would not, because it dies with the unmounted tabs.
    masses_views: SelectionState,
    library_views: SelectionState,
    selected_row: Option<usize>,
    /// The entity a focused editor is open on. It takes the whole screen, rail
    /// included: the operator is working on one thing, and Back returns them to
    /// the screen they left rather than to a pane beside it.
    editing: Option<SharedString>,
    /// Set beside `editing` when the focused editor is an Arrangement's
    /// editor; `None` for the placeholder entities.
    editing_arrangement: Option<ArrangementId>,
    /// One editor entity per visit: closing the editor drops it, and its edit
    /// session with it.
    arrangement_editor: Option<Entity<ArrangementEditor>>,
    /// Redraws the shell with the editor (save state, tabs).
    _editor_observer: Option<Subscription>,
    /// The flush a guarded navigation is waiting on. Owned here; replacing or
    /// dropping it cancels the wait, and it clears itself when it finishes.
    navigation: Option<gpui::Task<()>>,
    /// The Arrangement details panel while it is open over the focused view.
    arrangement_details: Option<Entity<ArrangementDetailsPanel>>,
    /// The parish library the Songs screens read.
    library_store: Entity<LibraryStore>,
    /// The toast of the last saved Markdown draft, taken back when the next
    /// draft opens.
    draft_toast: Option<String>,
    /// Query, filters, selection and scroll of Library → Songs. Owned here so
    /// they outlive the screen that draws them.
    songs: Entity<SongsWorkspace>,
    _songs_observer: Subscription,
    /// Opens the frames the Songs workspace asks for.
    _songs_events: Subscription,
    /// The frame that covers the workspace, while one is open.
    focused: Option<Focused>,
    /// What closes the frame: its events and its redraws.
    _focused_subscriptions: Vec<Subscription>,
    /// Counts frames opened, so each one rises on its own.
    frame_generation: u64,
    /// Set until the frame's first draw has started its rise.
    frame_fresh: bool,
    /// The picker a test installed, kept so a store swap carries it over.
    picker: Option<Rc<dyn FilePicker>>,
    /// The Themes destination's page.
    themes: Entity<ThemeLibrary>,
    _themes_observer: Subscription,
    templates: Entity<TemplateLibrary>,
    _templates_observer: Subscription,
    /// Library → Responses & Prayers.
    prayers: Entity<ResponsesBrowser>,
    _prayers_observer: Subscription,
    /// Library → General Presentations.
    presentations: Entity<PresentationsBrowser>,
    _presentations_observer: Subscription,
    /// Selection, archived toggle and scroll of Library → Choirs.
    choirs: Entity<ChoirsWorkspace>,
    _choirs_observer: Subscription,
    /// The list of Settings pages.
    settings: Pages,
    /// Settings, Parish. It lives as long as the shell, so what is typed and
    /// not yet stored is still there on return.
    parish: Entity<ParishPage>,
    _parish_events: Subscription,
    list_scroll: Scroll,
    viewer_scroll: Scroll,
    /// The focused editor's body keeps its own scroll rather than sharing the
    /// viewer's: the two are never on screen together, so one handle would hand
    /// the operator back a viewer scrolled to a position they never chose.
    editor_scroll: Scroll,
    /// The header's History button, so closing History hands focus back to it.
    history_focus: FocusHandle,
    /// The header's Back button and Arrangement details button, so the tests
    /// can walk the real Tab order from the editor's arrival focus.
    back_focus: FocusHandle,
    details_focus: FocusHandle,
    registry: RegionRegistry,
    /// Where the rail last laid its entries out, which its pill travels
    /// between (Decision 301).
    rail_track: Track,
    /// Masses → Upcoming, History and Archive.
    masses: Entity<MassesIndex>,
    _masses_observer: Subscription,
    /// The content beneath the header enters after a navigation change
    /// (Decision 301): this counts the changes, and says which way the last
    /// one moved.
    page: (u64, PageChange),
    /// The local view the last tab change left, for the side the next one
    /// slides in from.
    page_tab: Option<usize>,
    overlays: OverlayHost,
    /// Initial focus of the quit confirmation: **Quit**.
    quit_focus: gpui::FocusHandle,
    /// The operator confirmed quitting; the close that follows is let through.
    quit_confirmed: bool,
    environment: UiEnvironment,
    preferences_restore_pending: bool,
    appearance_changed_since_startup: bool,
    scale_changed_since_startup: bool,
    save_preferences: Option<Rc<dyn Fn(UiPreferences)>>,
    /// The recovery journal's writer, when the runtime started one. A
    /// Presenter session records through it.
    journal: Option<crate::recovery::JournalWriter>,
    /// Whether the startup journal check still holds Present back (T1.7d).
    startup_check: StartupCheck,
    /// The 150 ms indicator and 5 s safety timers of a pending check.
    /// Dropping them cancels both.
    _startup_check_timers: Option<gpui::Task<()>>,
    focus_handle: FocusHandle,
    _appearance_subscription: Subscription,
    _focus_lost: Subscription,
    /// Operator-only return guidance while the pointer is over congregation
    /// output. It renders only here, never in the congregation window.
    cursor_locator: Option<CursorLocator>,
    _output_subscription: Option<Subscription>,
    /// The Diagnostics destination's Performance panel state: startup, memory,
    /// and the last bench run.
    diagnostics: PerformanceState,
    /// How ready each stored Mass is. It stands still while a Presenter is
    /// open.
    readiness: Entity<ReadinessStore>,
    /// The Presenter while the window is in Presenter Mode. While it is
    /// `Some` the root renders only it; every preparation field above is
    /// untouched (T1.6 WP1).
    presenter: Option<Entity<PresenterView>>,
    mode: platform::presenter_mode::PresenterMode,
    /// The snapshot read an entry is waiting on; dropping it cancels the entry.
    presenter_load: Option<gpui::Task<()>>,
    /// Builds the display source a Presenter's output reads. GPUI by default;
    /// tests install an in-memory one before the Presenter opens.
    display_source: Rc<dyn Fn() -> Box<dyn crate::output::DisplaySource>>,
    _presenter_exit: Option<Subscription>,
    /// Where focus was when the Presenter opened, for the way back.
    return_focus: Option<gpui::WeakFocusHandle>,
}

impl ShellView {
    pub const CONNECTION_STATUS: &str = "Offline";

    pub fn new(build_identity: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_preferences(build_identity, UiPreferences::default(), None, window, cx)
    }

    /// Supplying a save sink starts a pending restore; the caller must finish it with
    /// [`Self::finish_preferences_restore`] before subsequent changes can be persisted.
    pub fn with_preferences(
        build_identity: &'static str,
        preferences: UiPreferences,
        save_preferences: Option<Rc<dyn Fn(UiPreferences)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let environment = UiEnvironment::new(preferences, resolved_appearance(window.appearance()));
        let appearance_subscription = cx.observe_window_appearance(window, |this, window, cx| {
            this.change_environment(
                EnvironmentChange::SystemAppearanceChanged(resolved_appearance(
                    window.appearance(),
                )),
                false,
                cx,
            );
        });
        let views = |destination: Destination, cx: &mut Context<Self>| {
            SelectionState::new(
                destination
                    .local_views()
                    .iter()
                    .map(|view| Choice::new(*view))
                    .collect(),
                Some(0),
                cx,
            )
        };
        let shell = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| match shell.upgrade() {
            Some(shell) => shell.update(cx, |shell, cx| shell.allow_close(window, cx)),
            None => true,
        });
        // Shells built without the runtime read an empty, ready library; the
        // runtime swaps in the real store with `set_library_store`.
        let library_store = cx.new(|cx| LibraryStore::with_library(SongLibrary::new(), cx));
        let overlays = OverlayHost::new(cx);
        let songs = cx.new(|cx| SongsWorkspace::new(library_store.clone(), window, cx));
        songs.update(cx, |songs, _| songs.set_overlays(overlays.clone()));
        let songs_observer = cx.observe(&songs, |_, _, cx| cx.notify());
        let songs_events = cx.subscribe_in(&songs, window, Self::songs_asked);
        let choirs = cx.new(|cx| ChoirsWorkspace::new(library_store.clone(), window, cx));
        let choirs_observer = cx.observe(&choirs, |_, _, cx| cx.notify());
        let source = Rc::new(library_store.read(cx).storage_slot());
        let (parish, parish_events) = parish_page(source, &library_store, &overlays, window, cx);
        let (themes, themes_observer) = theme_library(&library_store, &overlays, cx);
        let (templates, templates_observer) = template_library(&library_store, &overlays, cx);
        let source = Rc::new(library_store.read(cx).storage_slot());
        let (prayers, prayers_observer) =
            prayers_browser(source, &library_store, &overlays, window, cx);
        let source = Rc::new(library_store.read(cx).storage_slot());
        let (presentations, presentations_observer) =
            presentations_browser(source, &library_store, &overlays, window, cx);
        let source = Rc::new(library_store.read(cx).storage_slot());
        let clock = Rc::new(masses_index::SystemClock);
        let readiness = readiness_store(&library_store, cx);
        let (masses, masses_observer) = masses_index(
            source,
            clock,
            &library_store,
            &readiness,
            &overlays,
            window,
            cx,
        );
        Self {
            build_identity,
            destination: Destination::default(),
            masses_views: views(Destination::Masses, cx),
            library_views: views(Destination::Library, cx),
            selected_row: None,
            editing: None,
            editing_arrangement: None,
            arrangement_editor: None,
            _editor_observer: None,
            navigation: None,
            arrangement_details: None,
            library_store,
            draft_toast: None,
            songs,
            _songs_observer: songs_observer,
            _songs_events: songs_events,
            focused: None,
            _focused_subscriptions: Vec::new(),
            frame_generation: 0,
            frame_fresh: false,
            picker: None,
            themes,
            _themes_observer: themes_observer,
            templates,
            _templates_observer: templates_observer,
            prayers,
            _prayers_observer: prayers_observer,
            presentations,
            _presentations_observer: presentations_observer,
            choirs,
            _choirs_observer: choirs_observer,
            settings: Pages::new(cx),
            parish,
            _parish_events: parish_events,
            list_scroll: Scroll::new(),
            viewer_scroll: Scroll::new(),
            editor_scroll: Scroll::new(),
            history_focus: cx.focus_handle(),
            back_focus: cx.focus_handle(),
            details_focus: cx.focus_handle(),
            registry: RegionRegistry::default(),
            rail_track: Track::default(),
            masses,
            _masses_observer: masses_observer,
            readiness,
            page: (0, PageChange::Destination),
            page_tab: Some(0),
            overlays,
            quit_focus: cx.focus_handle(),
            quit_confirmed: false,
            environment,
            preferences_restore_pending: save_preferences.is_some(),
            appearance_changed_since_startup: false,
            scale_changed_since_startup: false,
            save_preferences,
            journal: None,
            startup_check: StartupCheck::Done,
            _startup_check_timers: None,
            focus_handle: cx.focus_handle(),
            _focus_lost: cx.on_focus_lost(window, Self::keep_the_keyboard),
            _appearance_subscription: appearance_subscription,
            cursor_locator: None,
            _output_subscription: None,
            diagnostics: PerformanceState::default(),
            presenter: None,
            mode: Default::default(),
            presenter_load: None,
            display_source: Rc::new(|| Box::new(crate::output::GpuiDisplaySource)),
            _presenter_exit: None,
            return_focus: None,
        }
    }

    /// The focused control left the page: an item was removed, or a button
    /// went with the width that needed it. Shortcuts are dispatched from where
    /// the keyboard is, so it goes to the nearest place still drawn. In
    /// Presenter Mode that is the timeline, so that Space keeps advancing
    /// whatever a surface left behind the Presenter does.
    fn keep_the_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(presenter) = &self.presenter {
            presenter.update(cx, |view, cx| view.focus_timeline(window, cx));
        } else {
            let drawn = window.focus_lost_restore_target(cx);
            window.focus(&drawn.unwrap_or_else(|| self.focus_handle.clone()), cx);
        }
    }

    /// The operator window was asked to close (Alt+F4, the close button).
    /// A close the operator already confirmed goes through; any other opens
    /// the **Quit Ordo?** dialog, once, and is cancelled.
    pub(crate) fn allow_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.quit_confirmed {
            return true;
        }
        let shell = cx.entity().downgrade();
        let on_quit = move |window: &mut Window, cx: &mut App| {
            shell
                .update(cx, |shell, cx| shell.confirm_quit(window, cx))
                .ok();
        };
        match self.presenter.clone() {
            Some(presenter) => {
                presenter.update(cx, |view, cx| view.request_quit(window, cx, on_quit));
            }
            // Presenter Mode is still reading its snapshot: no layer is
            // mounted to ask on, and there is no output to protect.
            None if self.mode.is_presenter() => return true,
            None => {
                if self.overlays.top(cx).as_deref() != Some(quit::TITLE) {
                    // An edited Markdown draft is not saved anywhere, so the
                    // dialog names it and keeping it is the default.
                    let edited = match &self.focused {
                        Some(Focused::MarkdownDraft(draft)) => {
                            let draft = draft.read(cx);
                            draft.has_edits(cx).then(|| draft.file().to_owned())
                        }
                        _ => None,
                    };
                    // Nor is what stands typed in a creation form.
                    let typed = self.masses.read(cx).unsaved_form(cx);
                    let unsaved = match (edited, typed) {
                        (Some(file), _) => Some(format!(
                            "The draft of {file} isn't saved. Quitting discards your edits to it; the file itself isn't changed."
                        )),
                        (None, typed) => {
                            typed.map(|typed| format!("{typed} Quitting discards it."))
                        }
                    };
                    let overlay = match unsaved {
                        Some(said) => quit::draft_confirmation(&self.quit_focus, said, on_quit),
                        None => quit::confirmation(&self.quit_focus, false, on_quit),
                    };
                    self.overlays.open(overlay, window, cx);
                    cx.notify();
                }
            }
        }
        false
    }

    /// Quit was chosen. The output is taken down safely first, then the
    /// window closes, which runs the existing shutdown path unchanged.
    fn confirm_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A form being saved is waited for. When that is refused, what is
        // typed is asked about again.
        let written = self.masses.update(cx, |masses, cx| masses.when_written(cx));
        if let Some(written) = written {
            self.navigation = Some(cx.spawn_in(window, async move |shell, cx| {
                written.await;
                let _ = shell.update_in(cx, |shell, window, cx| {
                    shell.navigation = None;
                    let refused = shell.masses.read(cx).unsaved_form(cx).is_some();
                    let covered = shell.mode.is_presenter() || shell.presenter.is_some();
                    if refused && !covered {
                        shell.allow_close(window, cx);
                    } else {
                        shell.confirm_quit(window, cx);
                    }
                });
            }));
            return;
        }
        // A Mass with an edit still to save is written and left first.
        if self.masses.read(cx).plan_unsaved(cx) {
            let shell = cx.weak_entity();
            let quiet = self.mode.is_presenter() || self.presenter.is_some();
            let then: masses_index::Then = Rc::new(move |window, cx| {
                let _ = shell.update(cx, |shell, cx| shell.confirm_quit(window, cx));
            });
            self.masses
                .update(cx, |masses, cx| masses.leave_then(then, quiet, window, cx));
            return;
        }
        // An open Template Editor is written and left first.
        if self.templates.read(cx).editing() {
            let shell = cx.weak_entity();
            self.leave_templates(
                Rc::new(move |window, cx| {
                    let _ = shell.update(cx, |shell, cx| shell.confirm_quit(window, cx));
                }),
                window,
                cx,
            );
            return;
        }
        // An open Theme Editor asks about unsaved changes first.
        if self.themes.read(cx).editing() {
            let shell = cx.weak_entity();
            self.leave_theme(
                Rc::new(move |window, cx| {
                    let _ = shell.update(cx, |shell, cx| shell.confirm_quit(window, cx));
                }),
                window,
                cx,
            );
            return;
        }
        // A named entry that is not stored is asked about, and an open
        // Library entry is written first.
        let held = self
            .library_pages()
            .into_iter()
            .find(|page| page.unsaved(cx) || page.unsettled(cx));
        if let Some(page) = held {
            let shell = cx.weak_entity();
            self.leave_library_page(
                page.as_ref(),
                Rc::new(move |window, cx| {
                    let _ = shell.update(cx, |shell, cx| shell.confirm_quit(window, cx));
                }),
                window,
                cx,
            );
            return;
        }
        // An open Arrangement editor must be durable first; a failed flush
        // keeps the window open behind the save dialog.
        self.guarded(Rc::new(Self::quit_after_choirs), window, cx);
    }

    /// Choir details that are pending or failed to save are not dropped by
    /// quitting: they are written first, and a failure asks.
    fn quit_after_choirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.choirs.read(cx).needs_flush() {
            self.quit_after_parish(window, cx);
            return;
        }
        let flush = self
            .choirs
            .update(cx, |choirs, cx| choirs.request_navigation(cx));
        let ask = Self::open_choir_save_guard;
        self.quit_once_written(flush, "a choir", Self::quit_after_parish, ask, window, cx);
    }

    /// What is typed on the Parish page is written before quitting too.
    fn quit_after_parish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.parish.read(cx).needs_flush(cx) {
            self.finish_quit(window, cx);
            return;
        }
        let flush = self
            .parish
            .update(cx, |parish, cx| parish.request_navigation(window, cx));
        let ask = Self::open_parish_save_guard;
        let named = "the parish settings";
        self.quit_once_written(flush, named, Self::finish_quit, ask, window, cx);
    }

    /// Takes the next step of a quit once `flush` has written what a page
    /// holds, and asks when it couldn't. With a Presenter up nothing may cover
    /// it, so the quit goes on.
    fn quit_once_written(
        &mut self,
        flush: Task<NavigationGuard>,
        named: &'static str,
        next: QuitStep,
        ask: QuitStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigation = Some(cx.spawn_in(window, async move |shell, cx| {
            let guard = flush.await;
            let _ = shell.update_in(cx, |shell, window, cx| {
                shell.navigation = None;
                match guard {
                    NavigationGuard::Proceed => next(shell, window, cx),
                    // Live-output safety comes first, as in `guarded`.
                    NavigationGuard::Blocked
                        if shell.mode.is_presenter() || shell.presenter.is_some() =>
                    {
                        eprintln!("ordo: {named} could not be saved before quitting");
                        next(shell, window, cx);
                    }
                    NavigationGuard::Blocked => ask(shell, window, cx),
                }
            });
        }));
    }

    /// [`Self::open_save_guard`] for the Choirs workspace, on the way to quit.
    fn open_choir_save_guard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Naming the Choir sets this apart from the editor's dialog that may
        // have just closed, and from whatever screen is showing.
        let names = self.choirs.read(cx).unsaved_names(cx);
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let description = format!(
            "Leaving now would lose the changes to {} that aren\u{2019}t saved.",
            choir_list(&names)
        );
        let retry: QuitStep = |shell, window, cx| {
            shell.choirs.update(cx, |choirs, cx| choirs.retry_save(cx));
            shell.quit_after_choirs(window, cx);
        };
        let discard: QuitStep = |shell, window, cx| {
            shell
                .choirs
                .update(cx, |choirs, cx| choirs.leave_without_saving(cx));
            shell.quit_after_parish(window, cx);
        };
        self.ask_before_quitting(description, Some(retry), discard, window, cx);
    }

    /// The same for the Parish page. After a conflict or damage a retry could
    /// only fail again, so it is not offered.
    fn open_parish_save_guard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let retry: QuitStep = |shell, window, cx| {
            shell.parish.update(cx, |parish, cx| parish.retry_save(cx));
            shell.quit_after_parish(window, cx);
        };
        let discard: QuitStep = |shell, window, cx| {
            shell
                .parish
                .update(cx, |parish, cx| parish.discard(window, cx));
            shell.finish_quit(window, cx);
        };
        let retry = self.parish.read(cx).can_retry().then_some(retry);
        let description =
            "Leaving now would lose changes to the Parish settings that aren\u{2019}t saved.";
        self.ask_before_quitting(description.into(), retry, discard, window, cx);
    }

    /// **Retry save**, **Keep editing** and **Leave without saving**, on the
    /// way to quit.
    fn ask_before_quitting(
        &mut self,
        description: String,
        retry: Option<QuitStep>,
        discard: QuitStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = cx.weak_entity();
        let leave = {
            let (shell, overlays) = (shell.clone(), self.overlays.clone());
            move |window: &mut Window, cx: &mut App| {
                overlays.close_top(window, cx);
                let _ = shell.update(cx, |shell, cx| discard(shell, window, cx));
            }
        };
        let dialog = Overlay::dialog(SAVE_GUARD_TITLE).description(description);
        let dialog = match retry {
            Some(retry) => dialog
                .primary("Retry save", move |window, cx| {
                    let _ = shell.update(cx, |shell, cx| retry(shell, window, cx));
                })
                .secondary("Keep editing", |_, _| {}),
            None => dialog.primary("Keep editing", |_, _| {}),
        };
        let dialog =
            dialog.leading_gated("Leave without saving", |_| Availability::Available, leave);
        self.overlays.open(dialog, window, cx);
        cx.notify();
    }

    /// The quit itself, once nothing unsaved stands in the way.
    fn finish_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(presenter) = self.presenter.clone() {
            presenter.update(cx, |view, cx| {
                view.close_output_safely(cx);
                view.end_session();
            });
        }
        self.quit_confirmed = true;
        window.remove_window();
    }

    /// Give the shell the runtime's journal writer. Without one a Presenter
    /// session is not journaled (the lab and most tests).
    pub fn set_journal_writer(&mut self, writer: crate::recovery::JournalWriter) {
        self.journal = Some(writer);
    }

    /// Replaces the display-source factory a Presenter opened afterwards uses.
    #[cfg(test)]
    pub(crate) fn set_display_source(
        &mut self,
        factory: Rc<dyn Fn() -> Box<dyn crate::output::DisplaySource>>,
    ) {
        self.display_source = factory;
    }

    /// Mirrors the congregation-output controller's cursor locator into this
    /// operator workspace. Observation runs after the controller's update
    /// completes, so the shell never re-enters it.
    pub fn follow_output(&mut self, output: &Entity<CongregationOutput>, cx: &mut Context<Self>) {
        self.cursor_locator = output.read(cx).cursor_locator();
        self._output_subscription = Some(cx.observe(output, |this, output, cx| {
            let locator = output.read(cx).cursor_locator();
            if this.cursor_locator != locator {
                this.cursor_locator = locator;
                cx.notify();
            }
        }));
        cx.notify();
    }

    pub fn cursor_locator(&self) -> Option<CursorLocator> {
        self.cursor_locator
    }

    /// The operator-only cursor locator: a prominent strip naming the way
    /// back to the operator display, derived from the actual topology.
    fn cursor_locator_strip(&self, locator: CursorLocator, gutter: f32) -> impl IntoElement {
        let scale = self.environment.preferences().scale;
        let palette = tokens::palette(self.environment.appearance());
        let direction = locator.direction;
        div()
            .debug_selector(move || format!("cursor-locator-{direction:?}"))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
            .px(px(gutter))
            .py(px(scale.apply(tokens::spacing::RELATED)))
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.warning))
            .bg(rgb(palette.surface_secondary))
            .child(
                div()
                    .text_color(rgb(palette.warning))
                    .child("Pointer is on the congregation display"),
            )
            .child(div().child(locator.instruction()))
    }

    pub fn destination(&self) -> Destination {
        self.destination
    }

    /// The active local view of the current destination, or `None` where the
    /// destination has no local views at all.
    pub fn local_view(&self, cx: &App) -> Option<&'static str> {
        let views = self.destination.local_views();
        self.local_views()
            .and_then(|state| state.selected(cx))
            .and_then(|index| views.get(index).copied())
    }

    /// What the current destination's list and viewer are showing.
    fn context(&self, cx: &App) -> &'static str {
        self.local_view(cx).unwrap_or(self.destination.label())
    }

    pub fn selected_row(&self) -> Option<usize> {
        self.selected_row
    }

    pub fn editing(&self) -> Option<&SharedString> {
        self.editing.as_ref()
    }

    /// The Arrangement whose overview is open, if that is what the focused
    /// editor shows.
    pub fn editing_arrangement(&self) -> Option<ArrangementId> {
        self.editing_arrangement
    }

    /// Whether the operator confirmed Quit and the window is closing.
    #[cfg(test)]
    pub(crate) fn quit_confirmed(&self) -> bool {
        self.quit_confirmed
    }

    /// The Arrangement editor, while one is open.
    pub fn arrangement_editor(&self) -> Option<&Entity<ArrangementEditor>> {
        self.arrangement_editor.as_ref()
    }

    /// The overlay host the shell's surfaces and toasts live on.
    #[cfg(test)]
    pub(crate) fn overlays(&self) -> &OverlayHost {
        &self.overlays
    }

    /// The Songs workspace entity.
    pub fn songs(&self) -> &Entity<SongsWorkspace> {
        &self.songs
    }

    /// The library store the Songs screens read.
    pub fn library_store(&self) -> &Entity<LibraryStore> {
        &self.library_store
    }

    /// Points the Songs screens at the real parish store.
    pub fn set_library_store(
        &mut self,
        store: Entity<LibraryStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.songs = cx.new(|cx| SongsWorkspace::new(store.clone(), window, cx));
        let overlays = self.overlays.clone();
        self.songs
            .update(cx, |songs, _| songs.set_overlays(overlays));
        self._songs_observer = cx.observe(&self.songs, |_, _, cx| cx.notify());
        self._songs_events = cx.subscribe_in(&self.songs, window, Self::songs_asked);
        if let Some(picker) = self.picker.clone() {
            self.songs.update(cx, |songs, _| songs.set_picker(picker));
        }
        self.choirs = cx.new(|cx| ChoirsWorkspace::new(store.clone(), window, cx));
        self._choirs_observer = cx.observe(&self.choirs, |_, _, cx| cx.notify());
        let source = Rc::new(store.read(cx).storage_slot());
        (self.parish, self._parish_events) =
            parish_page(source, &store, &self.overlays, window, cx);
        (self.themes, self._themes_observer) = theme_library(&store, &self.overlays, cx);
        #[cfg(test)]
        if let Some(picker) = self.picker.clone() {
            self.themes
                .update(cx, |themes, _| themes.set_picker(picker));
        }
        (self.templates, self._templates_observer) = template_library(&store, &self.overlays, cx);
        let source = Rc::new(store.read(cx).storage_slot());
        (self.prayers, self._prayers_observer) =
            prayers_browser(source, &store, &self.overlays, window, cx);
        let source = Rc::new(store.read(cx).storage_slot());
        (self.presentations, self._presentations_observer) =
            presentations_browser(source, &store, &self.overlays, window, cx);
        #[cfg(test)]
        if let Some(picker) = self.picker.clone() {
            self.presentations
                .update(cx, |presentations, _| presentations.set_picker(picker));
        }
        let source = Rc::new(store.read(cx).storage_slot());
        let clock = Rc::new(masses_index::SystemClock);
        self.readiness = readiness_store(&store, cx);
        if self.startup_check.is_pending()
            || self.presenter_load.is_some()
            || self.mode.is_presenter()
        {
            self.hold_readiness(true, cx);
        }
        (self.masses, self._masses_observer) = masses_index(
            source,
            clock,
            &store,
            &self.readiness,
            &self.overlays,
            window,
            cx,
        );
        self.library_store = store;
        cx.notify();
    }

    /// The Themes destination's page, for tests.
    #[cfg(test)]
    pub(crate) fn themes(&self) -> &Entity<ThemeLibrary> {
        &self.themes
    }

    /// Masses → Upcoming, History and Archive, for tests.
    #[cfg(test)]
    pub(crate) fn masses(&self) -> &Entity<MassesIndex> {
        &self.masses
    }

    /// The readiness of the stored Masses, for tests.
    #[cfg(test)]
    pub(crate) fn readiness(&self) -> &Entity<ReadinessStore> {
        &self.readiness
    }

    /// Replaces where those lists read from and what they take today to be,
    /// for a test.
    #[cfg(test)]
    pub(crate) fn set_masses(
        &mut self,
        source: Rc<dyn MassesSource>,
        clock: Rc<dyn Clock>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = self.library_store.clone();
        (self.masses, self._masses_observer) = masses_index(
            source,
            clock,
            &store,
            &self.readiness,
            &self.overlays,
            window,
            cx,
        );
        cx.notify();
    }

    /// The Masses → Templates page, for tests.
    #[cfg(test)]
    pub(crate) fn templates(&self) -> &Entity<TemplateLibrary> {
        &self.templates
    }

    /// Replaces where Mass templates are read and written, for a test.
    #[cfg(test)]
    pub(crate) fn set_template_source(
        &mut self,
        source: Rc<dyn TemplateSource>,
        cx: &mut Context<Self>,
    ) {
        let overlays = self.overlays.clone();
        let store = self.library_store.clone();
        self.templates = cx.new(|cx| TemplateLibrary::new(source, &store, overlays, cx));
        self._templates_observer = cx.observe(&self.templates, |_, _, cx| cx.notify());
        cx.notify();
    }

    /// Library → Responses & Prayers, for tests.
    #[cfg(test)]
    pub(crate) fn prayers(&self) -> &Entity<ResponsesBrowser> {
        &self.prayers
    }

    /// Replaces where Responses and prayers are read and written, for a test.
    #[cfg(test)]
    pub(crate) fn set_prayers_source(
        &mut self,
        source: Rc<dyn Source<Responses>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = self.library_store.clone();
        (self.prayers, self._prayers_observer) =
            prayers_browser(source, &store, &self.overlays, window, cx);
        cx.notify();
    }

    /// Library → General Presentations, for tests.
    #[cfg(test)]
    pub(crate) fn presentations(&self) -> &Entity<PresentationsBrowser> {
        &self.presentations
    }

    /// Replaces where General Presentations are read and written, for a test.
    #[cfg(test)]
    pub(crate) fn set_presentations_source(
        &mut self,
        source: Rc<dyn Source<Presentations>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = self.library_store.clone();
        (self.presentations, self._presentations_observer) =
            presentations_browser(source, &store, &self.overlays, window, cx);
        if let Some(picker) = self.picker.clone() {
            self.presentations
                .update(cx, |presentations, _| presentations.set_picker(picker));
        }
        cx.notify();
    }

    /// Replaces where Themes are read and written, for a test.
    #[cfg(test)]
    pub(crate) fn set_theme_source(
        &mut self,
        source: Rc<dyn ThemeLibrarySource>,
        cx: &mut Context<Self>,
    ) {
        let overlays = self.overlays.clone();
        let store = self.library_store.clone();
        self.themes = cx.new(|cx| ThemeLibrary::new(source, &store, overlays, cx));
        self._themes_observer = cx.observe(&self.themes, |_, _, cx| cx.notify());
        cx.notify();
    }

    /// Replaces how files are picked for Import, for a test. A store swap
    /// keeps it.
    #[cfg(test)]
    pub(crate) fn set_picker(&mut self, picker: Rc<dyn FilePicker>, cx: &mut Context<Self>) {
        self.songs
            .update(cx, |songs, _| songs.set_picker(picker.clone()));
        self.themes
            .update(cx, |themes, _| themes.set_picker(picker.clone()));
        self.presentations.update(cx, |presentations, _| {
            presentations.set_picker(picker.clone());
        });
        self.picker = Some(picker);
    }

    /// The frame that covers the workspace, for tests: the review, if that is
    /// what is open.
    #[cfg(test)]
    pub(crate) fn import_review(&self) -> Option<&Entity<ImportReview>> {
        match &self.focused {
            Some(Focused::ImportReview(review)) => Some(review),
            _ => None,
        }
    }

    /// The Markdown draft, if that is what covers the workspace, for tests.
    #[cfg(test)]
    pub(crate) fn markdown_draft(&self) -> Option<&Entity<MarkdownDraftView>> {
        match &self.focused {
            Some(Focused::MarkdownDraft(draft)) => Some(draft),
            _ => None,
        }
    }

    /// Whether a full-workspace import frame covers the screen.
    pub fn has_frame(&self) -> bool {
        self.focused.is_some()
    }

    /// The Songs workspace asked for a frame: opens it, unless one is open.
    fn songs_asked(
        &mut self,
        _: &Entity<SongsWorkspace>,
        event: &SongsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.focused.is_some() {
            return;
        }
        match event {
            SongsEvent::OpenReview(staging) => {
                let store = self.library_store.clone();
                let picker = self.songs.read(cx).picker();
                let overlays = self.overlays.clone();
                let review = cx.new(|cx| {
                    let mut review = ImportReview::new(staging.clone(), store, picker, window, cx);
                    // Compare contents opens over the review.
                    review.set_overlays(overlays);
                    review
                });
                let events = cx.subscribe_in(&review, window, Self::review_answered);
                let observer = cx.observe(&review, |_, _, cx| cx.notify());
                self.open_frame(Focused::ImportReview(review), vec![events, observer], cx);
            }
            SongsEvent::OpenDraft { file, bytes, draft } => {
                if let Some(toast) = self.draft_toast.take() {
                    self.overlays.dismiss_toast(toast, cx);
                }
                let store = self.library_store.clone();
                let overlays = self.overlays.clone();
                let draft = cx.new(|cx| {
                    let mut view = MarkdownDraftView::new(
                        file.clone(),
                        bytes.clone(),
                        (**draft).clone(),
                        store,
                        window,
                        cx,
                    );
                    view.set_overlays(overlays);
                    view
                });
                let events = cx.subscribe_in(&draft, window, Self::draft_answered);
                let observer = cx.observe(&draft, |_, _, cx| cx.notify());
                self.open_frame(Focused::MarkdownDraft(draft), vec![events, observer], cx);
            }
        }
    }

    /// Puts `frame` over the workspace; it rises on its first draw.
    fn open_frame(
        &mut self,
        frame: Focused,
        subscriptions: Vec<Subscription>,
        cx: &mut Context<Self>,
    ) {
        self.focused = Some(frame);
        self._focused_subscriptions = subscriptions;
        self.frame_generation += 1;
        self.frame_fresh = true;
        cx.notify();
    }

    /// Drops the frame; what it held is discarded.
    fn close_frame(&mut self) {
        self.focused = None;
        self._focused_subscriptions.clear();
    }

    /// What the review decided: **Cancel import** returns to Import, and an
    /// approved import returns to Songs with the first Song it created or
    /// updated selected and its row focused (Decision 26).
    fn review_answered(
        &mut self,
        _: &Entity<ImportReview>,
        event: &ImportReviewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ImportReviewEvent::Cancelled => {
                self.close_frame();
                self.songs.update(cx, |songs, cx| songs.focus_import(cx));
            }
            ImportReviewEvent::Committed(outcome) => {
                let library = self.library_store.read(cx).library();
                let song = outcome.songs.first().copied().or_else(|| {
                    outcome
                        .arrangements
                        .iter()
                        .chain(&outcome.replaced)
                        .find_map(|id| library.arrangement(*id).ok().map(|a| a.song()))
                });
                self.close_frame();
                match song {
                    Some(song) => self
                        .songs
                        .update(cx, |songs, cx| songs.show_imported(song, window, cx)),
                    None => self.songs.update(cx, |songs, cx| songs.focus_import(cx)),
                }
                self.overlays
                    .notify(Toast::confirmation(IMPORTED_TOAST), cx);
                cx.notify();
            }
        }
    }

    /// What the draft decided: **Discard draft** returns to Import, and a
    /// saved draft is replaced by the ordinary editor on its Arrangement.
    fn draft_answered(
        &mut self,
        draft: &Entity<MarkdownDraftView>,
        event: &MarkdownDraftEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            MarkdownDraftEvent::Discarded => {
                self.close_frame();
                self.songs.update(cx, |songs, cx| songs.focus_import(cx));
            }
            MarkdownDraftEvent::Saved(id) => {
                let title = draft
                    .read(cx)
                    .parsed()
                    .document
                    .song
                    .title
                    .trim()
                    .to_owned();
                self.close_frame();
                self.open_arrangement(*id, cx);
                let saved = format!("Saved {title}.");
                self.draft_toast = Some(saved.clone());
                self.overlays.notify(Toast::confirmation(saved), cx);
            }
        }
    }

    /// Draws the frame that covers the workspace, rising from the bottom over
    /// the slideover timing (fading under reduced motion).
    fn import_frame(
        &mut self,
        frame: Focused,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let environment = self.environment;
        let body = match frame {
            Focused::ImportReview(review) => review.update(cx, |review, cx| {
                review.render_frame(environment, window, cx)
            }),
            Focused::MarkdownDraft(draft) => {
                draft.update(cx, |draft, cx| draft.render_frame(environment, window, cx))
            }
        };
        let distance = f32::from(window.viewport_size().height);
        if std::mem::take(&mut self.frame_fresh) {
            // The state under this id may have outlived the last frame or be
            // new; either way this frame starts from the beginning.
            let _ = ui::motion::entrance("focused-frame", 0, distance, window, cx);
        }
        let entrance =
            ui::motion::entrance("focused-frame", self.frame_generation, distance, window, cx);
        div()
            .id("focused-frame")
            // The shell's place for the keyboard when nothing else holds it.
            .track_focus(&self.focus_handle)
            .debug_selector(|| "focused-frame".into())
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .debug_selector(|| "focused-frame-page".into())
                    .relative()
                    .size_full()
                    .top(px(entrance.offset))
                    .opacity(entrance.opacity)
                    .child(body),
            )
            .into_any_element()
    }

    fn showing_templates(&self, cx: &App) -> bool {
        self.destination == Destination::Masses && self.local_view(cx) == Some("Templates")
    }

    /// The list of Masses being shown: Upcoming, History or Archive.
    fn showing_index(&self, cx: &App) -> Option<masses_index::Tab> {
        if self.destination != Destination::Masses {
            return None;
        }
        self.local_view(cx).and_then(masses_index::Tab::of)
    }

    /// Switches Masses to its Templates tab, as choosing the tab does.
    fn open_templates(&self, cx: &mut Context<Self>) -> masses_index::OpenTemplates {
        let shell = cx.weak_entity();
        Rc::new(move |_, cx| {
            let _ = shell.update(cx, |shell, cx| shell.show_view("Templates", cx));
        })
    }

    /// Switches the destination to its local view `name`, as its tab does.
    fn show_view(&mut self, name: &str, cx: &mut Context<Self>) {
        let views = self.destination.local_views().iter();
        let at = views.into_iter().position(|view| *view == name);
        if let (Some(at), Some(views)) = (at, self.local_views().cloned()) {
            views.select(at, cx);
            self.change_page(PageChange::Tab(at), cx);
            cx.notify();
        }
    }

    /// Ctrl+N on Masses.
    fn new_celebration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let away = self.destination != Destination::Masses
            || self.mode.is_presenter()
            || self.presenter.is_some()
            || self.editing.is_some()
            || self.focused.is_some()
            || self.templates.read(cx).editing()
            || self.masses.read(cx).opened().is_some();
        if away {
            return;
        }
        self.masses
            .update(cx, |masses, cx| masses.new_celebration(window, cx));
    }

    /// Whether the list and viewer are Library → Songs.
    fn showing_songs(&self, cx: &App) -> bool {
        self.destination == Destination::Library && self.local_view(cx) == Some(rail::SONGS_VIEW)
    }

    /// Whether the list and viewer are Library → Choirs.
    fn showing_choirs(&self, cx: &App) -> bool {
        self.destination == Destination::Library && self.local_view(cx) == Some(CHOIRS_VIEW)
    }

    fn library_pages(&self) -> LibraryPages {
        [
            Rc::new(self.prayers.clone()),
            Rc::new(self.presentations.clone()),
        ]
    }

    /// The reusable entries the list and viewer show, if they do.
    fn shown_library_page(&self, cx: &App) -> Option<Rc<dyn LibraryPage>> {
        if self.destination != Destination::Library {
            return None;
        }
        let view = self.local_view(cx)?;
        let mut pages = self.library_pages().into_iter();
        pages.find(|page| page.name() == view)
    }

    /// The Choirs workspace entity.
    pub fn choirs(&self) -> &Entity<ChoirsWorkspace> {
        &self.choirs
    }

    /// Opens an Arrangement's overview in the focused-editor frame.
    pub fn open_arrangement(&mut self, id: ArrangementId, cx: &mut Context<Self>) {
        self.open_arrangement_on(id, TaskTab::Lyrics, cx);
    }

    /// [`Self::open_arrangement`] on a chosen task tab: a restore rebuilds the
    /// editor where the operator was (Decision 8).
    fn open_arrangement_on(&mut self, id: ArrangementId, tab: TaskTab, cx: &mut Context<Self>) {
        self.open_arrangement_at(id, tab, None, cx);
    }

    /// [`Self::open_arrangement_on`] with the keyboard in a section's words, at
    /// one of its Slides.
    fn open_arrangement_at(
        &mut self,
        id: ArrangementId,
        tab: TaskTab,
        words: Option<(SectionId, usize)>,
        cx: &mut Context<Self>,
    ) {
        let title = self.arrangement_title(id, cx);
        self.editing = Some(title.into());
        self.editing_arrangement = Some(id);
        let store = self.library_store.clone();
        let editor = cx.new(|cx| ArrangementEditor::new(id, store, cx));
        let overlays = self.overlays.clone();
        editor.update(cx, |editor, _| editor.set_overlays(overlays));
        // Replacing the old editor drops its session.
        self._editor_observer = Some(cx.observe(&editor, |_, _, cx| cx.notify()));
        if let Some((section, slide)) = words {
            editor.update(cx, |editor, _| editor.show_words(section, slide));
        }
        // An empty Arrangement puts focus on its Add first section action.
        let editor_takes_focus = editor.read(cx).wants_initial_focus();
        if tab == TaskTab::Sequence {
            editor.update(cx, |editor, cx| editor.show_sequence_tab(cx));
        }
        self.arrangement_editor = Some(editor);
        if !editor_takes_focus {
            self.registry.focus_region(WORKSPACE_ACTIONS);
        }
        cx.notify();
    }

    /// An Arrangement's title for the frame: its label, or a plain fallback
    /// when it is gone.
    fn arrangement_title(&self, id: ArrangementId, cx: &App) -> String {
        self.library_store
            .read(cx)
            .library()
            .arrangement_label(id)
            .unwrap_or_else(|_| "Arrangement".to_owned())
    }

    /// Drops the editor (and its session) and returns to the screen the
    /// operator left.
    fn close_editor(&mut self, cx: &mut Context<Self>) {
        self.drop_editor();
        // The invoker unmounts with this screen, so the region hands back its
        // remembered target or its first tab stop, the Open control the
        // operator left from.
        self.registry.focus_region(MAIN_EDITOR);
        cx.notify();
    }

    /// **Back**: the operator leaves the editor's page.
    fn leave_editor(&mut self, cx: &mut Context<Self>) {
        self.overlays.dismiss_confirmations(cx);
        self.close_editor(cx);
    }

    /// Drops the editor and its session without choosing where focus goes.
    fn drop_editor(&mut self) {
        self.editing = None;
        self.editing_arrangement = None;
        self.arrangement_editor = None;
        self._editor_observer = None;
    }

    /// Runs `then` once leaving the open Arrangement editor is safe.
    ///
    /// Everything that leaves the editor (Back, window close, Quit) goes
    /// through here: pending text is flushed through the edit session first.
    /// A successful flush leaves the session and continues; a failed one opens
    /// the save dialog and continues only if the operator chooses to leave
    /// without saving. In Presenter Mode the flush still runs but no dialog is
    /// opened: the continuation runs whatever the outcome.
    fn guarded(&mut self, then: Continuation, window: &mut Window, cx: &mut Context<Self>) {
        let editor = match self.arrangement_editor.clone() {
            Some(editor) => editor,
            None => {
                then(self, window, cx);
                return;
            }
        };
        if self.mode.is_presenter() || self.presenter.is_some() {
            // Live-output safety comes first: no dialog over the Presenter.
            // The flush still runs, so pending text is durable before the
            // continuation; a blocked flush is logged and the operator's
            // choice (quit, leave) stands.
            let flush = editor.update(cx, |editor, cx| editor.request_navigation(cx));
            self.navigation = Some(cx.spawn_in(window, async move |shell, cx| {
                let guard = flush.await;
                let _ = shell.update_in(cx, |shell, window, cx| {
                    shell.navigation = None;
                    if guard == NavigationGuard::Blocked {
                        eprintln!("ordo: lyrics could not be saved before leaving Presenter Mode");
                    }
                    then(shell, window, cx);
                });
            }));
            return;
        }
        let flush = editor.update(cx, |editor, cx| editor.request_navigation(cx));
        self.navigation = Some(cx.spawn_in(window, async move |shell, cx| {
            let guard = flush.await;
            let _ = shell.update_in(cx, |shell, window, cx| {
                shell.navigation = None;
                match guard {
                    NavigationGuard::Proceed => {
                        editor.update(cx, |editor, cx| editor.leave(cx));
                        then(shell, window, cx);
                    }
                    NavigationGuard::Blocked => shell.open_save_guard(then, window, cx),
                }
            });
        }));
    }

    /// The dialog a failed flush opens: **Retry save**, **Keep editing** and
    /// **Leave without saving**. The store's own message is never shown.
    fn open_save_guard(&mut self, then: Continuation, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.arrangement_editor.clone() else {
            then(self, window, cx);
            return;
        };
        let shell = cx.weak_entity();
        let retry = {
            let (shell, editor, then) = (shell.clone(), editor.clone(), then.clone());
            move |window: &mut Window, cx: &mut App| {
                editor.update(cx, |editor, cx| editor.retry_save(cx));
                let then = then.clone();
                let _ = shell.update(cx, |shell, cx| shell.guarded(then, window, cx));
            }
        };
        let leave = {
            let overlays = self.overlays.clone();
            move |window: &mut Window, cx: &mut App| {
                overlays.close_top(window, cx);
                editor.update(cx, |editor, cx| editor.leave_without_saving(cx));
                let then = then.clone();
                let _ = shell.update(cx, |shell, cx| then(shell, window, cx));
            }
        };
        let dialog = Overlay::dialog(SAVE_GUARD_TITLE)
            .description(SAVE_GUARD_DESCRIPTION)
            .primary("Retry save", retry)
            .secondary("Keep editing", |_, _| {})
            .leading_gated("Leave without saving", |_| Availability::Available, leave);
        self.overlays.open(dialog, window, cx);
        cx.notify();
    }

    /// The Arrangement details panel, while it is open.
    pub fn arrangement_details(&self) -> Option<&Entity<ArrangementDetailsPanel>> {
        self.arrangement_details.as_ref()
    }

    /// Opens the details of the Arrangement the focused view shows, as a
    /// slideover over it. A duplicate made from there opens in the focused
    /// view in its place. Does nothing without an open, editable Arrangement
    /// or while the panel is already open.
    pub fn open_arrangement_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.editing_arrangement else {
            return;
        };
        if self.arrangement_details.is_some() || !self.arrangement_editable(id, cx) {
            return;
        }
        // Pending lyric text is saved before the details open, so the
        // details save never races it (Decision 16).
        self.guarded_flush(Rc::new(Self::show_arrangement_details), window, cx);
    }

    /// The header's History button focus handle.
    #[cfg(test)]
    pub(crate) fn history_focus(&self) -> &FocusHandle {
        &self.history_focus
    }

    /// The header's Back button focus handle.
    #[cfg(test)]
    pub(crate) fn back_focus(&self) -> &FocusHandle {
        &self.back_focus
    }

    /// The header's Arrangement details button focus handle.
    #[cfg(test)]
    pub(crate) fn details_focus(&self) -> &FocusHandle {
        &self.details_focus
    }

    /// Opens History for the open Arrangement as a slideover over its editor.
    ///
    /// Pending lyric text is flushed through the edit session first
    /// (Decision 18). A flush that fails leaves the edit and the header's
    /// **Retry save** as they are, says so in a toast and opens nothing.
    pub fn open_arrangement_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(id), Some(editor)) = (self.editing_arrangement, self.arrangement_editor.clone())
        else {
            return;
        };
        if self.navigation.is_some()
            || self.arrangement_details.is_some()
            || self.overlays.depth(cx) > 0
        {
            return;
        }
        let flush = editor.update(cx, |editor, cx| editor.request_navigation(cx));
        self.navigation = Some(cx.spawn_in(window, async move |shell, cx| {
            let guard = flush.await;
            let _ = shell.update_in(cx, |shell, window, cx| {
                shell.navigation = None;
                match guard {
                    NavigationGuard::Proceed => shell.show_arrangement_history(id, window, cx),
                    NavigationGuard::Blocked => {
                        shell.overlays.notify(Toast::failure(HISTORY_BLOCKED), cx);
                    }
                }
            });
        }));
    }

    /// Mounts History over the editor. After a restore (or its Undo) the
    /// editor is rebuilt on the same Arrangement and the same tab, with a
    /// fresh edit session.
    fn show_arrangement_history(
        &mut self,
        id: ArrangementId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing_arrangement != Some(id)
            || self.overlays.depth(cx) > 0
            || self.mode.is_presenter()
            || self.presenter_load.is_some()
        {
            return;
        }
        let after = self.after_restore(id, cx);
        open_history(
            HistoryTarget::Arrangement(id),
            self.library_store.clone(),
            self.overlays.clone(),
            after,
            window,
            cx,
        );
    }

    /// The open editor and how many changes its session has seen.
    fn edit_mark(&self, cx: &App) -> Option<(EntityId, u64)> {
        let editor = self.arrangement_editor.as_ref()?;
        let session = editor.read(cx).session()?;
        Some((editor.entity_id(), session.read(cx).change_count()))
    }

    /// Whether the open editor of `id` holds edits made after `mark` that
    /// rebuilding it would lose.
    fn edited_since(&self, id: ArrangementId, mark: Option<(EntityId, u64)>, cx: &App) -> bool {
        let Some((editor, changes)) = self.edit_mark(cx) else {
            return false;
        };
        // An editor opened since the restore was sent starts from nothing.
        let before = mark
            .filter(|(marked, _)| *marked == editor)
            .map_or(0, |(_, changes)| changes);
        // A section name still being typed is in no session yet.
        if self
            .arrangement_editor
            .as_ref()
            .is_some_and(|editor| editor.read(cx).typing_rename(cx))
        {
            return true;
        }
        if changes == before {
            return false;
        }
        let Some(session) = self
            .arrangement_editor
            .as_ref()
            .and_then(|editor| editor.read(cx).session())
        else {
            return false;
        };
        let session = session.read(cx);
        // Typing that was taken back again leaves nothing to keep: the editor
        // then only holds what was stored before the restore.
        let stored = self
            .library_store
            .read(cx)
            .library()
            .arrangement(id)
            .map(|arrangement| arrangement.lyrics());
        !(session.save_state() == SaveState::Saved
            && session.content() == session.committed()
            && stored.is_ok_and(|stored| &stored != session.committed()))
    }

    /// What History calls after restoring (or undoing the restore of) the
    /// Arrangement `id` from this shell's editor.
    pub(crate) fn after_restore(&self, id: ArrangementId, cx: &mut Context<Self>) -> AfterRestore {
        let shell = cx.weak_entity();
        let flush_shell = shell.clone();
        // The editor and its change count when the restore was sent: anything
        // past that was typed while it ran.
        let mark: Rc<Cell<Option<(EntityId, u64)>>> = Rc::default();
        let marking = (shell.clone(), mark.clone());
        AfterRestore::keeping(move |target, _, cx| {
            let HistoryTarget::Arrangement(restored) = target else {
                return true;
            };
            shell
                .update(cx, |shell, cx| {
                    if shell.editing_arrangement != Some(restored) {
                        return true;
                    }
                    if shell.edited_since(restored, mark.get(), cx) {
                        // The typed text is saved over the restore, so the
                        // editor holding it stays.
                        shell.editing = Some(shell.arrangement_title(restored, cx).into());
                        cx.notify();
                        return false;
                    }
                    let tab = shell
                        .arrangement_editor
                        .as_ref()
                        .map_or(TaskTab::Lyrics, |editor| editor.read(cx).tab(cx));
                    shell.open_arrangement_on(restored, tab, cx);
                    true
                })
                .unwrap_or(true)
        })
        .submitting(move |cx| {
            let (shell, mark) = &marking;
            mark.set(
                shell
                    .upgrade()
                    .and_then(|shell| shell.read(cx).edit_mark(cx)),
            );
        })
        // An Undo writes over the head, so what the operator typed since the
        // restore is settled first and a failed save holds the Undo back.
        .flushing(move |_, cx| {
            // Only this Arrangement's own editor is settled, as for a
            // lifecycle Undo.
            let editor = flush_shell.upgrade().and_then(|shell| {
                let shell = shell.read(cx);
                (shell.editing_arrangement == Some(id))
                    .then(|| shell.arrangement_editor.clone())
                    .flatten()
            });
            match editor {
                Some(editor) => editor.update(cx, |editor, cx| editor.request_navigation(cx)),
                None => gpui::Task::ready(NavigationGuard::Proceed),
            }
        })
    }

    /// Runs a lifecycle action on the open Arrangement (or, from the banner of
    /// an Arrangement an archived Song suppresses, on that Song).
    ///
    /// Pending lyric text is flushed through the edit session first, and a
    /// failed flush stops the action. Afterwards an archived or deleted
    /// Arrangement closes its editor onto the Song's Arrangement list; a
    /// restore rebuilds the editor on the same tab so it is editable.
    pub fn run_arrangement_lifecycle(
        &mut self,
        target: LifecycleTarget,
        action: LifecycleAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.editing_arrangement else {
            return;
        };
        if self.navigation.is_some()
            || self.arrangement_details.is_some()
            || self.overlays.depth(cx) > 0
        {
            return;
        }
        let shell = cx.weak_entity();
        let flush_shell = shell.clone();
        // Read before the write: after a deletion the Arrangement is gone.
        let song = self
            .library_store
            .read(cx)
            .library()
            .arrangement(id)
            .ok()
            .map(|arrangement| arrangement.song());
        let after = AfterLifecycle::new(move |outcome, window, cx| {
            let _ = shell.update(cx, |shell, cx| {
                if shell.editing_arrangement != Some(id) {
                    return;
                }
                match outcome {
                    LifecycleOutcome::Archived(LifecycleTarget::Arrangement(_))
                    | LifecycleOutcome::Deleted(LifecycleTarget::Arrangement(_)) => {
                        shell.drop_editor();
                        match song {
                            // Back on the Songs screen: select the
                            // Arrangement's own Song and put focus on its
                            // Arrangement list, not on the region's
                            // remembered control.
                            Some(song) if shell.showing_songs(cx) => {
                                shell.songs.update(cx, |songs, cx| {
                                    songs.reveal(song, window, cx);
                                    songs.focus_arrangements(window, cx);
                                });
                            }
                            // Opened from elsewhere (the Choirs repertoire):
                            // the screen the operator left comes back and
                            // focus goes to its main region, as on Back.
                            // The Songs screen is not drawn, so it keeps no
                            // pending focus for a later visit.
                            _ => shell.registry.focus_region(MAIN_EDITOR),
                        }
                        cx.notify();
                    }
                    LifecycleOutcome::Restored(_) => {
                        let tab = shell
                            .arrangement_editor
                            .as_ref()
                            .map_or(TaskTab::Lyrics, |editor| editor.read(cx).tab(cx));
                        shell.open_arrangement_on(id, tab, cx);
                    }
                    _ => {}
                }
            });
        })
        .flushing(move |_, cx| {
            // Only this Arrangement's own editor is settled: an Undo that
            // runs after the operator opened another one must not be held
            // back by that editor's failed save.
            let editor = flush_shell.upgrade().and_then(|shell| {
                let shell = shell.read(cx);
                (shell.editing_arrangement == Some(id))
                    .then(|| shell.arrangement_editor.clone())
                    .flatten()
            });
            match editor {
                Some(editor) => editor.update(cx, |editor, cx| editor.request_navigation(cx)),
                None => gpui::Task::ready(NavigationGuard::Proceed),
            }
        });
        let store = self.library_store.clone();
        let host = self.overlays.clone();
        match action {
            LifecycleAction::Archive => confirm_archive(target, store, host, after, window, cx),
            LifecycleAction::Restore => restore(target, store, host, after, window, cx),
            LifecycleAction::DeletePermanently => {
                review_deletion(target, store, host, after, window, cx);
            }
        }
    }

    /// Like [`Self::guarded`], but the editor stays open afterwards.
    fn guarded_flush(&mut self, then: Continuation, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.arrangement_editor.clone() else {
            return;
        };
        let flush = editor.update(cx, |editor, cx| editor.request_navigation(cx));
        self.navigation = Some(cx.spawn_in(window, async move |shell, cx| {
            let guard = flush.await;
            let _ = shell.update_in(cx, |shell, window, cx| {
                shell.navigation = None;
                match guard {
                    NavigationGuard::Proceed => then(shell, window, cx),
                    NavigationGuard::Blocked => shell.open_save_guard(then, window, cx),
                }
            });
        }));
    }

    /// Mounts the details panel over the focused editor.
    fn show_arrangement_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.editing_arrangement else {
            return;
        };
        if self.arrangement_details.is_some() || !self.arrangement_editable(id, cx) {
            return;
        }
        let shell = cx.weak_entity();
        let report = {
            let shell = shell.clone();
            Rc::new(
                move |outcome: arrangement_details::Outcome, _: &mut Window, cx: &mut App| {
                    let _ = shell.update(cx, |shell, cx| match outcome {
                        arrangement_details::Outcome::Duplicated(copy) => {
                            shell.open_arrangement(copy, cx);
                        }
                        // The saved details may have changed the label the
                        // focused view is titled with.
                        arrangement_details::Outcome::Saved(saved) => {
                            if shell.editing_arrangement == Some(saved) {
                                let title = shell.arrangement_title(saved, cx);
                                shell.editing = Some(title.into());
                                cx.notify();
                            }
                        }
                        arrangement_details::Outcome::Created(_) => {}
                    });
                },
            )
        };
        let closed = Rc::new(move |cx: &mut App| {
            let _ = shell.update(cx, |shell, cx| {
                shell.arrangement_details = None;
                cx.notify();
            });
        });
        let panel = ArrangementDetailsPanel::open_edit(
            self.library_store.clone(),
            id,
            self.overlays.clone(),
            report,
            closed,
            window,
            cx,
        );
        self.arrangement_details = Some(panel);
        cx.notify();
    }

    /// Whether the Arrangement and its Song are active, so its details can be
    /// edited.
    fn arrangement_editable(&self, id: ArrangementId, cx: &App) -> bool {
        let library = self.library_store.read(cx).library();
        library.arrangement(id).is_ok_and(|arrangement| {
            !arrangement.is_archived()
                && library
                    .song(arrangement.song())
                    .is_ok_and(|song| !song.is_archived())
        })
    }

    /// The name of the F6 region that holds focus, for tests.
    #[cfg(test)]
    pub(crate) fn focused_region(&self, window: &Window, cx: &App) -> Option<SharedString> {
        self.registry.focused_region(window, cx)
    }

    pub fn environment(&self) -> UiEnvironment {
        self.environment
    }

    fn local_views(&self) -> Option<&SelectionState> {
        match self.destination {
            Destination::Masses => Some(&self.masses_views),
            Destination::Library => Some(&self.library_views),
            _ => None,
        }
    }

    /// Changes destination. An open Arrangement editor is flushed first: a
    /// failed flush opens the save dialog and the destination changes only if
    /// the operator leaves without saving.
    pub fn open(&mut self, destination: Destination, window: &mut Window, cx: &mut Context<Self>) {
        self.open_toward(destination, None, false, window, cx);
    }

    /// [`Self::open`], and for the Library on the entry an item of the open
    /// Mass asked for. `way` goes along with the change, so that a change
    /// refused on the way leaves nothing behind. `staged_let_go` does too: the
    /// operator let the staged Mass Theme go for this one change.
    fn open_toward(
        &mut self,
        destination: Destination,
        way: Option<(LibraryPlace, MassItemId)>,
        staged_let_go: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.destination == destination {
            return;
        }
        // What is typed on the Parish page is written on the way out. A failed
        // or refused one stays on the page.
        if self.destination == Destination::Settings {
            self.parish
                .update(cx, |parish, cx| parish.flush(window, cx));
        }
        // A form with something typed asks first.
        let shell = cx.weak_entity();
        let again = |staged_let_go| -> masses_index::Then {
            let shell = shell.clone();
            Rc::new(move |window, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.open_toward(destination, way, staged_let_go, window, cx)
                });
            })
        };
        let held = self.masses.update(cx, |masses, cx| {
            masses.keep_form(again(staged_let_go), window, cx)
        });
        // Going to Masses from the Theme Editor is the way back to the chooser.
        let held = held
            || destination != Destination::Masses
                && !staged_let_go
                && self.masses.update(cx, |masses, cx| {
                    masses.keep_staged_theme(again(true), window, cx)
                });
        if held {
            return;
        }
        if self.masses.read(cx).plan_unsaved(cx) {
            let shell = cx.weak_entity();
            let then: masses_index::Then = Rc::new(move |window, cx| {
                let _ = shell.update(cx, |shell, cx| shell.open_now(destination, way, window, cx));
            });
            self.masses
                .update(cx, |masses, cx| masses.leave_then(then, false, window, cx));
        } else if self.templates.read(cx).editing() {
            let shell = cx.weak_entity();
            self.leave_templates(
                Rc::new(move |window, cx| {
                    let _ =
                        shell.update(cx, |shell, cx| shell.open_now(destination, way, window, cx));
                }),
                window,
                cx,
            );
        } else if self.themes.read(cx).editing() {
            let shell = cx.weak_entity();
            self.leave_theme(
                Rc::new(move |window, cx| {
                    let _ =
                        shell.update(cx, |shell, cx| shell.open_now(destination, way, window, cx));
                }),
                window,
                cx,
            );
        } else if let Some(page) = self
            .library_pages()
            .into_iter()
            .find(|page| page.drafting(cx) || page.unsettled(cx))
        {
            let shell = cx.weak_entity();
            self.leave_library_page(
                page.as_ref(),
                Rc::new(move |window, cx| {
                    let _ =
                        shell.update(cx, |shell, cx| shell.open_now(destination, way, window, cx));
                }),
                window,
                cx,
            );
        } else if self.arrangement_editor.is_some() {
            self.guarded(
                Rc::new(move |shell, window, cx| shell.open_now(destination, way, window, cx)),
                window,
                cx,
            );
        } else {
            self.open_now(destination, way, window, cx);
        }
    }

    /// **Edit selected theme** of the Mass Theme chooser: the Theme Editor opens
    /// once the Mass is saved. What is staged goes along and is not asked about.
    /// The chooser stays when the save or the Theme is refused.
    fn edit_mass_theme(
        &mut self,
        chooser: &Entity<ThemeChooser>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.destination != Destination::Masses {
            return;
        }
        let Some(visit) = chooser.read(cx).visit(cx) else {
            return;
        };
        if !self
            .themes
            .update(cx, |themes, cx| themes.can_edit(visit.theme(), cx))
        {
            self.overlays.notify(Toast::failure(THEME_NOT_OPENED), cx);
            return;
        }
        if !self.masses.read(cx).plan_unsaved(cx) {
            self.show_mass_theme(chooser, window, cx);
            return;
        }
        let (shell, chooser) = (cx.weak_entity(), chooser.clone());
        let then: masses_index::Then = Rc::new(move |window, cx| {
            let _ = shell.update(cx, |shell, cx| {
                shell.show_mass_theme(&chooser, window, cx);
            });
        });
        self.masses
            .update(cx, |masses, cx| masses.leave_then(then, false, window, cx));
    }

    /// Opens the editor on what `chooser` has staged by now, or puts the chooser
    /// up again when that Theme has gone meanwhile.
    fn show_mass_theme(
        &mut self,
        chooser: &Entity<ThemeChooser>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(visit) = chooser.read(cx).visit(cx) else {
            return;
        };
        let shell = cx.weak_entity();
        let back: masses_index::Then = Rc::new(move |window, cx| {
            let _ = shell.update(cx, |shell, cx| {
                shell.open(Destination::Masses, window, cx);
            });
        });
        let opened = self.themes.update(cx, |themes, cx| {
            themes.edit_for_mass(visit.theme(), back, cx)
        });
        if !opened {
            self.overlays.notify(Toast::failure(THEME_NOT_OPENED), cx);
            self.masses
                .update(cx, |masses, cx| masses.back_to_chooser(visit, cx));
            return;
        }
        self.open_now(Destination::Themes, None, window, cx);
        self.masses
            .update(cx, |masses, _| masses.hold_theme_visit(visit));
    }

    /// The Theme Editor was closed on the way to somewhere else than the Mass it
    /// was opened from.
    fn end_theme_visit(&mut self, cx: &mut Context<Self>) {
        self.themes.update(cx, |themes, _| themes.end_visit());
        self.masses
            .update(cx, |masses, _| masses.forget_theme_visit());
    }

    /// Runs `then` once the open Template Editor is left. In Presenter Mode no
    /// dialog is opened over the Presenter.
    fn leave_templates(
        &mut self,
        then: crate::masses::templates::Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let quiet = self.mode.is_presenter() || self.presenter.is_some();
        self.templates.update(cx, |templates, cx| {
            templates.leave_then(then, quiet, window, cx);
        });
    }

    /// Runs `then` once the open Theme Editor is left. With a Presenter up,
    /// a question here would not be seen, so the editor is dropped unasked.
    fn leave_theme(
        &mut self,
        then: crate::masses::templates::Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_presenter() || self.presenter.is_some() {
            self.themes.update(cx, |themes, cx| themes.close_editor(cx));
            window.defer(cx, move |window, cx| then(window, cx));
            return;
        }
        self.themes
            .update(cx, |themes, cx| themes.leave_editor_then(then, window, cx));
    }

    /// Runs `then` once a new entry is stored or given up and an open one is
    /// written. With a Presenter up a question would not be seen, so the new
    /// one is dropped unasked.
    fn leave_library_page(
        &mut self,
        page: &dyn LibraryPage,
        then: crate::masses::templates::Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let quiet = self.mode.is_presenter() || self.presenter.is_some();
        page.leave_then(then, quiet, window, cx);
    }

    /// Another local view was chosen while `held` had work open: the tab stays
    /// where it is until `leave` has settled it.
    fn leave_for_tab(
        &mut self,
        held: &str,
        to: usize,
        leave: impl FnOnce(&mut Self, crate::masses::templates::Then, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(views) = self.local_views().cloned() else {
            return;
        };
        let at = self.destination.local_views().iter();
        let Some(held) = at.into_iter().position(|view| *view == held) else {
            return;
        };
        views.select(held, cx);
        let shell = cx.weak_entity();
        leave(
            self,
            Rc::new(move |_, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    views.select(to, cx);
                    for page in shell.library_pages() {
                        page.leave(cx);
                    }
                    shell.change_page(PageChange::Tab(to), cx);
                    cx.notify();
                });
            }),
            window,
            cx,
        );
    }

    /// The destination change itself, once nothing unsaved stands in the way.
    fn open_now(
        &mut self,
        destination: Destination,
        way: Option<(LibraryPlace, MassItemId)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.destination == destination {
            return;
        }
        self.destination = destination;
        // Themes is where a visit just begun goes.
        let edited = match destination {
            Destination::Themes => None,
            _ => self.themes.update(cx, |themes, _| themes.end_visit()),
        };
        self.masses.update(cx, |masses, cx| {
            match (destination, edited) {
                (Destination::Masses, Some(theme)) => masses.theme_edited(theme),
                (Destination::Masses, None) => {}
                _ => masses.forget_theme_visit(),
            }
            if destination == Destination::Library {
                masses.set_way_back(way.map(|(_, item)| item), cx);
            }
            masses.leave_plan(cx);
            match destination {
                Destination::Masses => masses.come_back(cx),
                Destination::Library => {}
                _ => masses.forget_way_back(),
            }
        });
        if destination != Destination::Themes {
            self.themes.update(cx, |themes, cx| themes.leave(cx));
        }
        for page in self.library_pages() {
            page.leave(cx);
        }
        if let Some((place, _)) = way {
            self.show_place(place, window, cx);
        }
        self.change_page(PageChange::Destination, cx);
        self.page_tab = self.local_views().and_then(|state| state.selected(cx));
        // A destination keeps its own local view, but not another's selection:
        // row 2 of Upcoming means nothing in Songs.
        self.selected_row = None;
        self.editing = None;
        self.editing_arrangement = None;
        self.arrangement_editor = None;
        self._editor_observer = None;
        if let Some((LibraryPlace::Lyrics(id, section, slide), _)) = way {
            self.open_arrangement_at(id, TaskTab::Lyrics, Some((section, slide)), cx);
        }
        if destination == Destination::Diagnostics {
            self.sample_memory(cx);
        }
        if destination == Destination::Settings {
            self.parish.update(cx, |parish, cx| parish.refresh(cx));
        }
        cx.notify();
    }

    /// Puts the Library on `place`, as **Open in Library** and **Fix
    /// pagination** of a Mass ask. Lyrics are opened over Songs afterwards.
    fn show_place(&mut self, place: LibraryPlace, window: &mut Window, cx: &mut Context<Self>) {
        match place {
            LibraryPlace::Entry(LinkedEntry::Response(id)) => {
                self.show_view(responses_prayers::VIEW, cx);
                self.prayers.update(cx, |browser, cx| browser.show(id, cx));
            }
            LibraryPlace::Entry(LinkedEntry::Presentation(id)) => {
                self.show_view(general_presentations::VIEW, cx);
                self.presentations
                    .update(cx, |browser, cx| browser.show(id, cx));
            }
            LibraryPlace::Response(id, text) => {
                self.show_view(responses_prayers::VIEW, cx);
                self.prayers
                    .update(cx, |browser, cx| browser.show_words(id, text, cx));
            }
            LibraryPlace::Slide(id, text) => {
                self.show_view(general_presentations::VIEW, cx);
                self.presentations
                    .update(cx, |browser, cx| browser.show_words(id, text, cx));
            }
            LibraryPlace::Lyrics(id, ..) => {
                let songs = self.library_store.read(cx).library();
                let song = songs.arrangement(id).map(|held| held.song());
                if let Ok(song) = song {
                    self.show_place(LibraryPlace::Song(song), window, cx);
                }
            }
            LibraryPlace::Song(id) => {
                self.show_view(rail::SONGS_VIEW, cx);
                self.songs
                    .update(cx, |songs, cx| songs.reveal(id, window, cx));
            }
        }
    }

    /// Starts the entrance of the content beneath the header. A tab change
    /// records which way it moved, so the new view slides in from that side.
    fn change_page(&mut self, change: PageChange, cx: &mut App) {
        let change = match change {
            PageChange::Tab(to) => {
                let from = self.page_tab.replace(to).unwrap_or(to);
                if from == to {
                    return;
                }
                PageChange::Tab(usize::from(to > from))
            }
            PageChange::Destination => PageChange::Destination,
        };
        // What a confirmation reports belongs to the page it was said on.
        self.overlays.dismiss_confirmations(cx);
        self.page = (self.page.0 + 1, change);
    }

    /// Samples this process's resident memory on a background task. The panel
    /// shows the value when it lands; the GPUI thread never waits on the OS.
    fn sample_memory(&mut self, cx: &mut Context<Self>) {
        let sample = cx.background_spawn(async {
            ProcessSampler::new()
                .ok()
                .and_then(|mut sampler| sampler.sample())
        });
        // Stored, not detached: replacing or dropping the view cancels the sample.
        self.diagnostics.memory_task = Some(cx.spawn(async move |view, cx| {
            let sample = sample.await;
            let _ = view.update(cx, |view, cx| {
                view.diagnostics.rss_bytes = sample.map(|sample| sample.rss_bytes);
                cx.notify();
            });
        }));
    }

    /// Runs the Presenter bench on a background executor and stores its
    /// outcome when it finishes. A run already in flight is not restarted.
    fn run_presenter_bench(&mut self, cx: &mut Context<Self>) {
        if matches!(self.diagnostics.bench, diagnostics::BenchState::Running) {
            return;
        }
        self.diagnostics.bench = diagnostics::BenchState::Running;
        cx.notify();
        let work = cx.background_spawn(async { run_presenter_bench(BenchConfig::default()) });
        // Stored, not detached: dropping the view cancels a run still in flight.
        self.diagnostics.bench_task = Some(cx.spawn(async move |view, cx| {
            let outcome = work.await;
            let _ = view.update(cx, |view, cx| {
                view.diagnostics.bench = diagnostics::BenchState::Done(Box::new(outcome));
                cx.notify();
            });
        }));
    }

    pub fn finish_preferences_restore(
        &mut self,
        restored: Option<UiPreferences>,
        cx: &mut Context<Self>,
    ) {
        if !self.preferences_restore_pending {
            return;
        }
        let current = self.environment.preferences();
        let restored = restored.unwrap_or(current);
        let merged = UiPreferences {
            appearance: if self.appearance_changed_since_startup {
                current.appearance
            } else {
                restored.appearance
            },
            scale: if self.scale_changed_since_startup {
                current.scale
            } else {
                restored.scale
            },
            // T1.4b: when the Grid/List toggle lands, keep current.cue_view if it changed during startup (like appearance/scale).
            cue_view: restored.cue_view,
        };
        let changed_since_startup = mem::take(&mut self.appearance_changed_since_startup)
            | mem::take(&mut self.scale_changed_since_startup);
        self.preferences_restore_pending = false;
        self.change_environment(EnvironmentChange::SetPreferences(merged), false, cx);
        if changed_since_startup {
            self.save(merged);
        }
    }

    pub fn change_from_settings(&mut self, change: EnvironmentChange, cx: &mut Context<Self>) {
        self.change_environment(change, true, cx);
    }

    fn change_environment(
        &mut self,
        change: EnvironmentChange,
        persist: bool,
        cx: &mut Context<Self>,
    ) {
        let before = self.environment.preferences();
        if !self.environment.apply(change) {
            return;
        }
        let after = self.environment.preferences();
        if persist && after != before {
            self.appearance_changed_since_startup |= after.appearance != before.appearance;
            self.scale_changed_since_startup |= after.scale != before.scale;
            if !self.preferences_restore_pending {
                self.save(after);
            }
        }
        cx.notify();
    }

    fn save(&self, preferences: UiPreferences) {
        if let Some(save) = &self.save_preferences {
            save(preferences);
        }
    }

    /// The action seam for opening the Song Library, which a later menu and the
    /// acceptance path both use. It opens Library on the local view the
    /// operator left it on — Songs, until they change it.
    fn open_songs(&mut self, _: &OpenSongs, window: &mut Window, cx: &mut Context<Self>) {
        self.open(Destination::Library, window, cx);
    }
}

impl Focusable for ShellView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ShellView {
    fn gutter(&self, window: &Window) -> f32 {
        let scale = self.environment.preferences().scale;
        let collapsed = rail::collapsed(window.viewport_size().width.into(), scale);
        scale.apply(if collapsed {
            tokens::density::WORKSPACE_GUTTER_COMPACT
        } else {
            tokens::density::WORKSPACE_GUTTER_WIDE
        })
    }

    /// The workspace header: the destination's title, its local views, and
    /// its actions (Decision 302).
    ///
    /// Its height depends on the workspace width only: the row is always tall
    /// enough for a full-height control whether or not it holds one, and the
    /// title takes one line and ellipsizes. A wide workspace keeps its tabs on
    /// the title's row, sitting on the header's bottom edge; under `1000px` at
    /// the Interface scale they always take their own row, whatever is beside
    /// the title.
    fn header(&mut self, gutter: f32, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let environment = self.environment;
        let scale = environment.preferences().scale;
        let palette = tokens::palette(environment.appearance());
        let view = cx.entity().downgrade();
        let tabs = self.local_views().map(|state| {
            div()
                .debug_selector(|| "workspace-tabs".into())
                .flex_none()
                .min_w_0()
                .when(narrow, |tabs| tabs.w_full().px(px(gutter)))
                .child(
                    Tabs::new(
                        "local-views",
                        format!("{} views", self.destination.label()),
                        state,
                        environment,
                    )
                    .on_surface(palette.surface)
                    // The state is authoritative and notifies on its own; this
                    // is the redraw seam for what the local view *shows*.
                    .on_select(move |selected, window, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.selected_row = None;
                            if view.destination == Destination::Masses
                                && view.templates.read(cx).editing()
                                && let Some(selected) = selected
                                && view.local_view(cx) != Some("Templates")
                            {
                                view.leave_for_tab(
                                    "Templates",
                                    selected,
                                    Self::leave_templates,
                                    window,
                                    cx,
                                );
                                return;
                            }
                            if view.destination == Destination::Library {
                                let shown = view.local_view(cx);
                                let others = view.library_pages().into_iter();
                                for page in others.filter(|page| Some(page.name()) != shown) {
                                    if (page.drafting(cx) || page.unsettled(cx))
                                        && let Some(selected) = selected
                                    {
                                        let held = page.name();
                                        view.leave_for_tab(
                                            held,
                                            selected,
                                            move |shell, then, window, cx| {
                                                shell.leave_library_page(
                                                    page.as_ref(),
                                                    then,
                                                    window,
                                                    cx,
                                                );
                                            },
                                            window,
                                            cx,
                                        );
                                        return;
                                    }
                                    page.leave(cx);
                                }
                            }
                            if let Some(selected) = selected {
                                view.change_page(PageChange::Tab(selected), cx);
                            }
                            cx.notify();
                        });
                    }),
                )
        });
        let control = scale.apply(tokens::density::DEFAULT_CONTROL);
        let top = scale.apply(tokens::spacing::RELATED + tokens::spacing::UNIT);
        let action_gap = scale.apply(tokens::spacing::RELATED);
        let title = ui::primitives::truncated(
            div()
                .id("workspace-title")
                .debug_selector(|| "workspace-title".into())
                .min_w_0()
                .flex_shrink(1.0)
                .truncate()
                .pb(px(top))
                .text_size(px(scale.apply(tokens::typography::TITLE.size)))
                .child(self.destination.label()),
            self.destination.label(),
            environment,
        );
        let actions = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(action_gap))
            .pb(px(action_gap))
            .children(self.header_actions(narrow, cx))
            .child(self.present_entry(cx));
        let (inline_tabs, own_row) = if narrow { (None, tabs) } else { (tabs, None) };
        // A short window scrolls its panes; it does not compress the header.
        // `DESIGN.md` puts the current entity and the primary workspace action
        // among the things that are never truncated, and a flex child gives up
        // its own height unless it is told not to.
        div()
            .debug_selector(|| "workspace-header".into())
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(palette.surface))
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .child(
                div()
                    .debug_selector(|| "workspace-header-row".into())
                    .flex_none()
                    .flex()
                    .items_end()
                    .gap(px(scale.apply(tokens::spacing::GROUP)))
                    .px(px(gutter))
                    .pt(px(top))
                    // The floor: one full-height control and its padding, so
                    // an action appearing or leaving never moves what is below.
                    .min_h(px(top + control + action_gap))
                    .child(title)
                    .children(inline_tabs)
                    .child(div().flex_1())
                    .child(actions),
            )
            .children(own_row)
            .into_any_element()
    }

    /// Holds **Present** as a slow startup check does.
    #[cfg(test)]
    pub(crate) fn hold_present(&mut self, cx: &mut Context<Self>) {
        self.startup_check = StartupCheck::Pending { slow: true };
        cx.notify();
    }

    /// **Present**: enters Presenter Mode, the same path as the
    /// `EnterPresenter` action. It lives in the workspace header so it is
    /// reachable from every destination.
    fn present_entry(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let environment = self.environment;
        let palette = tokens::palette(environment.appearance());
        let view = cx.entity().downgrade();
        let label = match self.startup_check {
            StartupCheck::Pending { slow: true } => "Checking last session…",
            _ => "Present",
        };
        let waiting = self.startup_check.is_pending();
        Button::new("present", label, environment)
            .availability(if waiting {
                Availability::Disabled
            } else {
                Availability::Available
            })
            .icon(assets::icon::PLAY)
            .tooltip("Enter Presenter Mode")
            .on_surface(palette.surface)
            .on_activate(move |window, cx| {
                let _ = view.update(cx, |view, cx| view.enter_presenter(window, cx));
            })
    }

    /// The destination's own actions, at the header's trailing end.
    fn header_actions(&mut self, narrow: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let environment = self.environment;
        let palette = tokens::palette(environment.appearance());
        let widest = px(environment.preferences().scale.apply(HEADER_ACTION_WIDTH));
        let capped = move |action: AnyElement| div().max_w(widest).child(action).into_any_element();
        let overlays = self.overlays.clone();
        let slideover =
            move |title: &'static str, description: &'static str, body: &'static str| {
                let overlays = overlays.clone();
                move |window: &mut Window, cx: &mut App| {
                    overlays.clone().open(
                        Overlay::slideover(title)
                            .description(description)
                            .body(move |_, _, _| div().child(body).into_any_element()),
                        window,
                        cx,
                    );
                }
            };
        if self.destination == Destination::Themes {
            let actions = self.themes.update(cx, |themes, cx| {
                themes.header_actions(environment, narrow, cx)
            });
            return actions.into_iter().map(capped).collect();
        }
        // **New** sits with the list it adds to (mockup).
        if self.shown_library_page(cx).is_some() {
            return Vec::new();
        }
        if self.destination != Destination::Masses {
            // The Inspector `DESIGN.md` puts in a labeled right slideover when
            // the workspace is constrained.
            return vec![
                Button::new("inspector", "Inspector", environment)
                    .on_surface(palette.surface)
                    .on_activate(slideover(
                        "Inspector",
                        "Details and readiness",
                        "Nothing is selected.",
                    ))
                    .into_any_element(),
            ];
        }
        // The backup reminder (Decision 198) opens Transfer & Backup; it is a
        // standing warning, so it never shrinks.
        let (days, changes) = fixtures::BACKUP_REMINDER;
        let view = cx.entity().downgrade();
        let reminder = Button::new(
            "backup-reminder",
            format!("No backup in {days} days \u{b7} {changes} changes"),
            environment,
        )
        .icon(assets::icon::TRIANGLE_ALERT)
        .tone(Tone::Warning)
        .on_surface(palette.surface)
        .on_activate(move |window, cx| {
            let _ = view.update(cx, |view, cx| {
                view.open(Destination::TransferAndBackup, window, cx)
            });
        });
        // Without room for it, its label is the tooltip instead, so it is still
        // read out. A reason beside it, or a slow startup check, takes that room.
        let masses = self.masses.read(cx);
        let crowded = (masses.blocked(cx).is_some() && !masses.loading(cx))
            || matches!(self.startup_check, StartupCheck::Pending { slow: true });
        let reminder = if narrow || crowded {
            reminder.icon_only()
        } else {
            reminder.tooltip("Open Transfer & Backup")
        };
        // The `mass-templates` mockup's header holds this action alone.
        if self.showing_templates(cx) {
            let new = self
                .templates
                .update(cx, |templates, cx| templates.header_action(environment, cx));
            return new.into_iter().map(capped).collect();
        }
        let weak = cx.weak_entity();
        let masses = self.masses.read(cx);
        // A reason takes a line of its own, which moves the tabs. One that is
        // over in a moment is said when the button is used, as by its shortcut.
        let availability = match masses.blocked(cx).filter(|_| !masses.loading(cx)) {
            Some(why) => Availability::unavailable(why),
            None => Availability::Available,
        };
        let new = Button::new("masses-header-new", "New Celebration", environment)
            .tone(Tone::Primary)
            .availability(availability)
            .on_surface(palette.surface)
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |view, cx| view.new_celebration(window, cx));
            });
        let new = div()
            .debug_selector(|| "header-new-celebration".into())
            .child(new);
        vec![reminder.into_any_element(), capped(new.into_any_element())]
    }

    /// The primary list: one ruled column of rows. It is a bounded scrolling
    /// surface like every other, so it goes through `ui::scroll` rather than
    /// growing its own scroller and its own indicator.
    fn primary_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let environment = self.environment;
        let palette = tokens::palette(environment.appearance());
        if self.showing_songs(cx) {
            return self
                .songs
                .update(cx, |songs, cx| songs.render_list(environment, window, cx));
        }
        if self.showing_choirs(cx) {
            return self
                .choirs
                .update(cx, |choirs, cx| choirs.render_list(environment, window, cx));
        }
        if let Some(page) = self.shown_library_page(cx) {
            return page.render_list(environment, window, cx);
        }
        let selected = self.selected_row;
        let scroll = self.list_scroll.clone();
        let rows = rows(self.context(cx))
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                let view = cx.entity().downgrade();
                ListRow::new(("row", index), entry.title, environment)
                    .detail(entry.detail)
                    .badges(
                        entry
                            .season
                            .map(|(name, tone)| Badge::new(name, environment).tone(tone)),
                    )
                    .selected(selected == Some(index))
                    .on_surface(palette.background)
                    // Selection refreshes the viewer beside it and leaves focus
                    // on the row, which is what `DESIGN.md` asks a primary list
                    // for. Opening the entity is the separate deliberate act.
                    .on_activate(move |_, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.selected_row = Some(index);
                            cx.notify();
                        });
                    })
            })
            .collect::<Vec<_>>();
        div()
            .relative()
            .size_full()
            .child(
                list::arrows(scroll.bounded(div().id("primary-list")))
                    .size_full()
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            // A square pane, so the indicator's track runs its whole height.
            .children(scroll.indicator("primary-list", 0.0, window, cx, environment))
            .into_any_element()
    }

    /// The list of Settings pages, in the place of a primary list.
    fn settings_pages(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.weak_entity();
        self.settings.render(
            self.environment,
            Rc::new(move |row, window, cx| {
                let _ = view.update(cx, |view, cx| view.choose_settings_row(row, window, cx));
            }),
        )
    }

    fn choose_settings_row(
        &mut self,
        row: Option<Page>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = row else {
            return self.open(Destination::Diagnostics, window, cx);
        };
        if page == self.settings.page {
            return;
        }
        self.parish.update(cx, |parish, cx| match page {
            Page::Parish => parish.refresh(cx),
            Page::Interface => parish.flush(window, cx),
        });
        self.settings.page = page;
        self.viewer_scroll.handle().set_offset(Default::default());
        cx.notify();
    }

    /// Settings, Parish, for tests.
    #[cfg(test)]
    pub(crate) fn parish(&self) -> &Entity<ParishPage> {
        &self.parish
    }

    /// Puts the Parish page over `source`, for tests of what storage answers.
    #[cfg(test)]
    pub(crate) fn set_parish_source(
        &mut self,
        source: Rc<dyn ParishSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.parish, self._parish_events) =
            parish_page(source, &self.library_store, &self.overlays, window, cx);
    }

    /// The content viewer beside the list: what the selected entity is, and the
    /// way into its own screen.
    fn viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let environment = self.environment;
        let scale = environment.preferences().scale;
        let palette = tokens::palette(environment.appearance());
        let pane = || {
            div()
                .flex()
                .flex_col()
                .gap(px(scale.apply(tokens::spacing::GROUP)))
                .items_start()
        };
        if self.destination == Destination::Settings {
            if self.settings.page == Page::Parish {
                let scroll = self.viewer_scroll.handle().clone();
                return self.parish.update(cx, |parish, cx| {
                    parish.render(environment, scroll, window, cx)
                });
            }
            let view = cx.entity().downgrade();
            return settings::installation::panel(environment, move |change| {
                let view = view.clone();
                Box::new(move |_, cx| {
                    let _ = view.update(cx, |view, cx| view.change_from_settings(change, cx));
                })
            })
            .into_any_element();
        }
        if self.destination == Destination::Diagnostics {
            // The adapter does not change while the window is open, so read it
            // once, not on every render.
            if !self.diagnostics.gpu_specs_read {
                self.diagnostics.gpu_specs = window.gpu_specs();
                self.diagnostics.gpu_specs_read = true;
            }
            let view = cx.entity().downgrade();
            return diagnostics::panel(&self.diagnostics, environment, move |_, cx| {
                let _ = view.update(cx, |view, cx| view.run_presenter_bench(cx));
            })
            .into_any_element();
        }
        if self.destination == Destination::Themes {
            let gutter = self.gutter(window);
            return self.themes.update(cx, |themes, cx| {
                themes.render_page(environment, gutter, window, cx)
            });
        }
        if !self.destination.has_primary_list() {
            return pane()
                .child(format!(
                    "{} has no parish records.",
                    self.destination.label()
                ))
                .into_any_element();
        }
        if self.showing_songs(cx) {
            let shell = cx.entity().downgrade();
            let open: crate::songs::library::OpenArrangement = Rc::new(move |id, _, cx| {
                let _ = shell.update(cx, |shell, cx| shell.open_arrangement(id, cx));
            });
            return self.songs.update(cx, |songs, cx| {
                songs.render_detail(environment, open, window, cx)
            });
        }
        if self.showing_choirs(cx) {
            let shell = cx.entity().downgrade();
            let open: crate::songs::library::OpenArrangement = Rc::new(move |id, _, cx| {
                let _ = shell.update(cx, |shell, cx| shell.open_arrangement(id, cx));
            });
            return self.choirs.update(cx, |choirs, cx| {
                choirs.render_detail(environment, open, window, cx)
            });
        }
        if let Some(page) = self.shown_library_page(cx) {
            let gutter = self.gutter(window);
            return page.render_detail(environment, gutter, window, cx);
        }
        let view = cx.entity().downgrade();
        let Some(entry) = self
            .selected_row
            .and_then(|index| rows(self.context(cx)).into_iter().nth(index))
        else {
            return pane()
                .child("Select an item to see its details.")
                .into_any_element();
        };
        let title = entry.title.clone();
        pane()
            .w_full()
            .child(ui::primitives::truncated(
                div()
                    .id("viewer-title")
                    .debug_selector(|| "viewer-title".into())
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_size(px(scale.apply(tokens::typography::TITLE.size)))
                    .child(entry.title.clone()),
                entry.title,
                environment,
            ))
            .child(
                div()
                    .text_color(rgb(palette.text_muted))
                    .child(entry.detail),
            )
            .child(
                Button::new("open-editor", "Open", environment)
                    .on_surface(palette.background)
                    .on_activate(move |_, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.editing = Some(title.clone());
                            // The screen the operator is arriving on: its Back
                            // control is the first thing in Workspace actions.
                            view.registry.focus_region(WORKSPACE_ACTIONS);
                            cx.notify();
                        });
                    }),
            )
            .into_any_element()
    }

    /// The workspace: the rail beside the destination's header, list, and
    /// viewer. The right border belongs to the list column rather than to the
    /// gap between two padded panes, so it runs the whole height of the pair.
    fn workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let environment = self.environment;
        let scale = environment.preferences().scale;
        let palette = tokens::palette(environment.appearance());
        let collapsed = rail::collapsed(window.viewport_size().width.into(), scale);
        let gutter = self.gutter(window);

        let view = cx.entity().downgrade();
        let track = self.rail_track.clone();
        let rail = rail::render(
            self.destination,
            collapsed,
            &track,
            environment,
            move |destination| {
                let view = view.clone();
                Box::new(move |window, cx| {
                    let _ = view.update(cx, |view, cx| view.open(destination, window, cx));
                })
            },
            window,
            cx,
        );
        let rail_width = if collapsed {
            rail::collapsed_width(scale)
        } else {
            scale.apply(rail::EXPANDED_WIDTH) + tokens::border::SEPARATOR
        };
        let narrow =
            f32::from(window.viewport_size().width) - rail_width < scale.apply(NARROW_WORKSPACE);
        // A Mass's page has a header of its own, with **Present** kept, and no
        // tab strip.
        if self.showing_index(cx).is_some() && self.masses.read(cx).opened().is_some() {
            let present = self.present_entry(cx).into_any_element();
            let width = f32::from(window.viewport_size().width) - rail_width;
            // The planner's panes are regions of their own.
            let (header, page) = self.masses.update(cx, |masses, cx| {
                let regions = &mut self.registry;
                masses.render_plan(present, regions, environment, gutter, width, window, cx)
            });
            let frame = self.frame(rail.into_any_element(), header, page, window, cx);
            let keys = div()
                .id("masses-plan-keys")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(frame);
            return masses_index::back_gestures(keys, self.masses.downgrade()).into_any_element();
        }
        // The Theme Editor has a header of its own, with **Present** kept.
        let editing_theme =
            self.destination == Destination::Themes && self.themes.read(cx).editing();
        let header = if editing_theme {
            let present = self.present_entry(cx).into_any_element();
            self.themes.update(cx, |themes, cx| {
                themes.editor_header(environment, gutter, present, cx)
            })
        } else {
            None
        };
        let header = header.unwrap_or_else(|| self.header(gutter, narrow, cx));
        if let Some(tab) = self.showing_index(cx) {
            let open_templates = self.open_templates(cx);
            let page = self.masses.update(cx, |masses, cx| {
                masses.render_page(tab, open_templates, environment, gutter, window, cx)
            });
            let page = self
                .registry
                .region(PRIMARY_LIST, window, cx)
                .debug_selector(|| "shell-primary-list".into())
                .size_full()
                .child(page);
            return self.frame(
                rail.into_any_element(),
                header,
                page.into_any_element(),
                window,
                cx,
            );
        }
        if self.showing_templates(cx) {
            let width = f32::from(window.viewport_size().width) - rail_width;
            let editing = self.templates.read(cx).editing();
            let page = self.templates.update(cx, |templates, cx| {
                let regions = &mut self.registry;
                templates.render_page(regions, environment, gutter, width, window, cx)
            });
            // The editor's panes are regions of their own.
            let page = if editing {
                page
            } else {
                self.registry
                    .region(MAIN_EDITOR, window, cx)
                    .size_full()
                    .child(page)
                    .into_any_element()
            };
            return self.frame(rail.into_any_element(), header, page, window, cx);
        }
        let in_settings = self.destination == Destination::Settings;
        let list = if in_settings {
            Some(self.settings_pages(cx))
        } else {
            self.destination
                .has_primary_list()
                .then(|| self.primary_list(window, cx))
        };
        let list_width = if in_settings {
            SETTINGS_LIST_WIDTH
        } else {
            LIST_WIDTH
        };
        let viewer = self.viewer(window, cx);

        // Reading order: rail, header, list, viewer. Layout nests them; the
        // registry only needs to be their ancestor.
        let rail = rail.into_any_element();
        let list = list.map(|list| {
            self.registry
                .region(PRIMARY_LIST, window, cx)
                .debug_selector(move || {
                    if in_settings {
                        "shell-settings-pages".into()
                    } else {
                        "shell-primary-list".into()
                    }
                })
                .flex_none()
                .w(px(scale.apply(list_width)))
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .border_r(px(tokens::border::SEPARATOR))
                .border_color(rgb(palette.border))
                .child(list)
        });
        // The viewer scrolls rather than clipping: a pane that hides the rest
        // of what it holds, with nothing saying so, is the one thing worse
        // than a scrollbar.
        let scroll = self.viewer_scroll.clone();
        let own_scroll = self.showing_songs(cx)
            || self.showing_choirs(cx)
            || self.shown_library_page(cx).is_some()
            || self.destination == Destination::Themes;
        let viewer_region = self
            .registry
            .region(MAIN_EDITOR, window, cx)
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .overflow_hidden();
        // The Songs detail pane brings its own scroll region and padding.
        let viewer = if own_scroll {
            viewer_region.child(viewer)
        } else {
            viewer_region
                .child(
                    scroll
                        .bounded(div().id("viewer"))
                        .size_full()
                        .p(px(gutter))
                        .child(viewer),
                )
                .children(scroll.indicator("viewer", 0.0, window, cx, environment))
        };

        let body = div()
            .size_full()
            .flex()
            .children(list)
            .child(viewer)
            .into_any_element();
        self.frame(rail, header, body, window, cx)
    }

    /// The rail beside the header and the content beneath it. Only the content
    /// moves on a navigation change (Decision 301): the rail, the header, and
    /// the tab strip stay still.
    fn frame(
        &mut self,
        rail: AnyElement,
        header: AnyElement,
        body: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rail = self
            .registry
            .region(GLOBAL_NAVIGATION, window, cx)
            .flex_none()
            .child(rail);
        let header = self
            .registry
            .region(WORKSPACE_ACTIONS, window, cx)
            .flex_none()
            .child(header);
        let scale = self.environment.preferences().scale;
        let (generation, change) = self.page;
        let (dx, dy) = match change {
            // A new destination rises about 12px; a new tab view slides about
            // 24px in from the side the operator moved towards.
            PageChange::Destination => (0.0, scale.apply(PAGE_RISE)),
            PageChange::Tab(towards) => (
                if towards == 1 { 1.0 } else { -1.0 } * scale.apply(PAGE_SLIDE),
                0.0,
            ),
        };
        let entrance = ui::motion::entrance("workspace-page", generation, 1.0, window, cx);
        self.registry
            .root(window, cx)
            .track_focus(&self.focus_handle)
            .flex_1()
            .min_h_0()
            .flex()
            .child(rail)
            .child(
                div()
                    .debug_selector(|| "shell-workspace".into())
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(
                        div().flex_1().min_h_0().overflow_hidden().child(
                            div()
                                .debug_selector(|| "workspace-page".into())
                                .relative()
                                .size_full()
                                .left(px(dx * entrance.offset))
                                .top(px(dy * entrance.offset))
                                .opacity(entrance.opacity)
                                .child(body),
                        ),
                    ),
            )
            .into_any_element()
    }

    /// A focused editor takes the whole screen, rail included: the operator is
    /// working on one entity, and Back returns them to the screen they left
    /// rather than to a pane beside it.
    fn focused_editor(
        &mut self,
        entity: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let environment = self.environment;
        let scale = environment.preferences().scale;
        let palette = tokens::palette(environment.appearance());
        let gutter = self.gutter(window);
        let view = cx.entity().downgrade();
        let back = self.context(cx);
        let editor = self.arrangement_editor.clone();
        // An Arrangement's title is its label, which follows its details.
        let entity = match self.editing_arrangement {
            Some(id) => self.arrangement_title(id, cx).into(),
            None => entity,
        };
        let read_only = editor
            .as_ref()
            .is_some_and(|editor| editor.read(cx).is_read_only());
        let save_state = editor
            .as_ref()
            .and_then(|editor| editor.read(cx).save_state(cx));
        // Three panes fit when the sections list, a usable main editor and
        // the Inspector each get their minimum, with a gutter on both sides
        // of the two outer ones. Below that only the editor stays, and the
        // header gives its words to the title (mockup `headBtn`).
        let compact = f32::from(window.viewport_size().width)
            < scale.apply(LIST_WIDTH + MAIN_EDITOR_MIN_WIDTH + INSPECTOR_WIDTH) + 4.0 * gutter;
        let (back_focus, details_focus) = (self.back_focus.clone(), self.details_focus.clone());
        let details = self
            .editing_arrangement
            .is_some_and(|id| self.arrangement_editable(id, cx))
            .then(|| {
                let shell = cx.entity().downgrade();
                let button = Button::new("arrangement-details", "Arrangement details", environment)
                    .track_focus(&details_focus)
                    .icon(ui::assets::icon::SLIDERS_HORIZONTAL)
                    .on_surface(palette.background)
                    .on_activate(move |window, cx| {
                        let _ = shell
                            .update(cx, |shell, cx| shell.open_arrangement_details(window, cx));
                    });
                if compact {
                    button.icon_only().tooltip("Arrangement details")
                } else {
                    button
                }
            });
        // History reads archived Arrangements too.
        let history_focus = self.history_focus.clone();
        let history = self.editing_arrangement.map(|_| {
            let shell = cx.entity().downgrade();
            let button = Button::new("arrangement-history", "History", environment)
                .track_focus(&history_focus)
                .icon(ui::assets::icon::ROTATE_CCW_CLOCK)
                .on_surface(palette.background)
                .on_activate(move |window, cx| {
                    let _ =
                        shell.update(cx, |shell, cx| shell.open_arrangement_history(window, cx));
                });
            if compact {
                button.icon_only().tooltip("History")
            } else {
                button
            }
        });
        // The overflow follows History; Archive, Restore and Delete permanently
        // are offered by the domain from the Arrangement's own state.
        let overflow = self
            .editing_arrangement
            .and_then(|id| {
                let library = self.library_store.read(cx).library();
                library
                    .arrangement(id)
                    .ok()
                    .map(|arrangement| (id, arrangement_lifecycle_actions(arrangement)))
            })
            .map(|(id, actions)| {
                let shell = cx.entity().downgrade();
                lifecycle::overflow(
                    "arrangement-overflow",
                    LifecycleTarget::Arrangement(id),
                    actions,
                    move |action, window, cx| {
                        let _ = shell.update(cx, |shell, cx| {
                            shell.run_arrangement_lifecycle(
                                LifecycleTarget::Arrangement(id),
                                action,
                                window,
                                cx,
                            );
                        });
                    },
                    environment,
                    window,
                    cx,
                )
            });
        let readiness = editor
            .as_ref()
            .and_then(|editor| editor.read(cx).readiness_label(environment, cx));
        let save_label = save_state.map(|state| {
            div()
                .debug_selector(|| "editor-save-state".into())
                .flex_none()
                .text_size(px(scale.apply(tokens::typography::META.size)))
                .text_color(rgb(if state == SaveState::CouldntSave {
                    palette.warning
                } else {
                    palette.text_muted
                }))
                .child(state.label())
        });
        // After a failed save every structural control refuses; this is the
        // way back besides leaving.
        let retry = (save_state == Some(SaveState::CouldntSave))
            .then(|| editor.clone())
            .flatten()
            .map(|editor| {
                Button::new("editor-retry-save", "Retry save", environment)
                    .on_surface(palette.background)
                    .on_activate(move |_, cx| editor.update(cx, |editor, cx| editor.retry_save(cx)))
            });
        if let Some(editor) = editor.as_ref() {
            editor.update(cx, |editor, cx| editor.sync_tab_marker(window, cx));
        }
        let tabs = editor.as_ref().map(|editor| {
            let shell = cx.entity().downgrade();
            div()
                .debug_selector(|| "editor-tabs-row".into())
                .flex_none()
                .flex()
                .items_center()
                .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
                .px(px(gutter))
                .child(editor.read(cx).tabs(palette.background, environment, {
                    move |_, cx| {
                        let _ = shell.update(cx, |_, cx| cx.notify());
                    }
                }))
        });
        // The Arrangement's own archive wins; otherwise an archived Song is
        // what suppresses it, and that Song is what Restore brings back.
        let banner_target = self.editing_arrangement.and_then(|id| {
            let library = self.library_store.read(cx).library();
            let arrangement = library.arrangement(id).ok()?;
            if arrangement.is_archived() {
                Some((LifecycleTarget::Arrangement(id), false))
            } else {
                library
                    .song(arrangement.song())
                    .ok()
                    .filter(|song| song.is_archived())
                    .map(|_| (LifecycleTarget::Song(arrangement.song()), true))
            }
        });
        let archived = banner_target
            .filter(|_| read_only)
            .map(|(target, song_note)| {
                let shell = cx.entity().downgrade();
                div()
                    .debug_selector(|| "arrangement-archived-notice".into())
                    .flex_none()
                    .mx(px(gutter))
                    .mb(px(scale.apply(tokens::spacing::RELATED)))
                    .p(px(scale.apply(tokens::spacing::CONTROL_INSET)))
                    .rounded(px(scale.apply(tokens::radius::CONTROL)))
                    .border(px(tokens::border::SEPARATOR))
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.surface_secondary))
                    .text_color(rgb(palette.text))
                    .flex()
                    .items_center()
                    .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(crate::songs::library::detail::ARCHIVED),
                            )
                            .child(crate::songs::library::detail::banner_note(song_note)),
                    )
                    .child(
                        Button::new("arrangement-restore", "Restore", environment)
                            .tone(Tone::Primary)
                            .on_surface(palette.surface_secondary)
                            .on_activate(move |window, cx| {
                                let _ = shell.update(cx, |shell, cx| {
                                    shell.run_arrangement_lifecycle(
                                        target,
                                        LifecycleAction::Restore,
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    )
            });
        let header = div()
            .flex_none()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(scale.apply(tokens::spacing::GROUP)))
                    .px(px(gutter))
                    .py(px(scale.apply(tokens::spacing::GROUP)))
                    .child(
                        Button::new("back", format!("Back to {back}"), environment)
                            .track_focus(&back_focus)
                            // An icon that describes its action leads the
                            // label, so it has to point the way the control
                            // goes.
                            .icon(ui::assets::icon::CHEVRON_LEFT)
                            .on_surface(palette.background)
                            .on_activate(move |window, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.guarded(
                                        Rc::new(|view, _, cx| view.leave_editor(cx)),
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    )
                    .child(ui::primitives::truncated(
                        div()
                            .id("editor-title")
                            .debug_selector(|| "editor-title".into())
                            .min_w_0()
                            .truncate()
                            .text_size(px(scale.apply(tokens::typography::TITLE.size)))
                            .child(entity.clone()),
                        entity,
                        environment,
                    ))
                    .child(
                        div()
                            .flex_none()
                            .ml_auto()
                            .flex()
                            .items_center()
                            .gap(px(scale.apply(tokens::spacing::GROUP)))
                            .children(readiness)
                            .children(save_label)
                            .children(retry)
                            .children(details)
                            .children(history)
                            .children(overflow),
                    ),
            )
            .children(archived)
            .children(tabs)
            .child(
                div()
                    .w_full()
                    .border_t(px(tokens::border::SEPARATOR))
                    .border_color(rgb(palette.border)),
            );

        let header = self
            .registry
            .region(WORKSPACE_ACTIONS, window, cx)
            .flex_none()
            .child(header);
        let body_scroll = self.editor_scroll.handle().clone();
        let panes = editor.as_ref().map(|editor| {
            editor.update(cx, |e, cx| {
                e.set_body_scroll(body_scroll);
                e.panes(compact, environment, window, cx)
            })
        });
        let (sections, main, inspector) = match panes {
            Some(panes) => (panes.sections, panes.main, panes.inspector),
            None => (
                None,
                div()
                    .child("This entity has no editor yet.")
                    .into_any_element(),
                None,
            ),
        };
        let side_width = px(scale.apply(LIST_WIDTH));
        let sections = sections.map(|pane| {
            self.registry
                .region(PRIMARY_LIST, window, cx)
                .flex_none()
                .w(side_width)
                .h_full()
                .overflow_hidden()
                .p(px(gutter))
                .border_r(px(tokens::border::SEPARATOR))
                .border_color(rgb(palette.border))
                .child(pane)
        });
        let scroll = self.editor_scroll.clone();
        let body = self
            .registry
            .region(MAIN_EDITOR, window, cx)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .relative()
            .overflow_hidden()
            .child(
                scroll
                    .bounded(div().id("editor-body"))
                    .size_full()
                    .p(px(gutter))
                    .child(main),
            )
            .children(scroll.indicator("editor-body", 0.0, window, cx, environment));
        // Regions join the F6 cycle in call order: the Inspector is built after
        // the Main editor so it is visited last.
        let inspector = inspector.map(|pane| {
            self.registry
                .region(INSPECTOR, window, cx)
                .flex_none()
                .w(px(scale.apply(INSPECTOR_WIDTH)))
                .h_full()
                .overflow_hidden()
                .p(px(gutter))
                .border_l(px(tokens::border::SEPARATOR))
                .border_color(rgb(palette.border))
                .child(pane)
        });
        let panes = div()
            .flex_1()
            .min_h_0()
            .flex()
            .children(sections)
            .child(body)
            .children(inspector);

        let root = self
            .registry
            .root(window, cx)
            .track_focus(&self.focus_handle)
            .debug_selector(|| "focused-editor".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col();
        // The Editing keys bind under this context and never reach the
        // Presenter; they act on the session of the open editor.
        let root = match editor {
            Some(editor) => root
                .key_context(EDIT_SESSION_CONTEXT)
                .on_action({
                    let editor = editor.clone();
                    move |_: &Undo, _, cx| editor.update(cx, |editor, cx| editor.undo(cx))
                })
                .on_action(move |_: &Redo, _, cx| {
                    editor.update(cx, |editor, cx| editor.redo(cx));
                }),
            None => root,
        };
        root.child(header).child(panes).into_any_element()
    }
}

impl Render for ShellView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Only the first render sets the startup figure.
        if self.diagnostics.startup.time_to_first_paint().is_none() {
            self.diagnostics
                .startup
                .record_first_operator_paint(Instant::now());
        }
        let environment = self.environment;
        let scale = environment.preferences().scale;
        let palette = tokens::palette(environment.appearance());
        let gutter = self.gutter(window);
        let listed = self.presenter.is_none()
            && self.focused.is_none()
            && self.editing.is_none()
            && self.showing_index(cx).is_some()
            && self.masses.read(cx).opened().is_none();
        if !listed {
            self.masses.update(cx, |masses, _| masses.hide());
        }
        // In Presenter Mode the root renders only the Presenter: none of the
        // preparation chrome is built or mounted, and its state is not read.
        let content: Vec<AnyElement> = match self.presenter.clone() {
            Some(presenter) => vec![div().size_full().child(presenter).into_any_element()],
            None => {
                let frame = match &self.focused {
                    Some(Focused::ImportReview(review)) => {
                        Some(Focused::ImportReview(review.clone()))
                    }
                    Some(Focused::MarkdownDraft(draft)) => {
                        Some(Focused::MarkdownDraft(draft.clone()))
                    }
                    None => None,
                };
                let screen = match (frame, self.editing.clone()) {
                    (Some(frame), _) => self.import_frame(frame, window, cx),
                    (None, Some(entity)) => self.focused_editor(entity, window, cx),
                    (None, None) => self.workspace(window, cx),
                };
                self.preparation_chrome(screen, gutter, window, cx)
            }
        };

        div()
            .id("ordo-shell")
            .key_context("OrdoShell")
            .on_action(cx.listener(Self::open_songs))
            .on_action(cx.listener(|this, _: &UseSystemAppearance, _, cx| {
                this.change_from_settings(
                    EnvironmentChange::SetAppearance(PreparationAppearance::System),
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &UseLightAppearance, _, cx| {
                this.change_from_settings(
                    EnvironmentChange::SetAppearance(PreparationAppearance::Light),
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &UseDarkAppearance, _, cx| {
                this.change_from_settings(
                    EnvironmentChange::SetAppearance(PreparationAppearance::Dark),
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &IncreaseInterfaceScale, _, cx| {
                this.change_from_settings(EnvironmentChange::IncreaseScale, cx);
            }))
            .on_action(cx.listener(|this, _: &DecreaseInterfaceScale, _, cx| {
                this.change_from_settings(EnvironmentChange::DecreaseScale, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetInterfaceScale, _, cx| {
                this.change_from_settings(EnvironmentChange::ResetScale, cx);
            }))
            .on_action(cx.listener(|this, _: &EnterPresenter, window, cx| {
                this.enter_presenter(window, cx);
            }))
            .on_action(cx.listener(|this, _: &LeavePresenter, window, cx| {
                this.request_leave_presenter(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewCelebration, window, cx| {
                this.new_celebration(window, cx);
            }))
            .size_full()
            .flex()
            .flex_col()
            .font_family(tokens::typography::OPERATOR_FAMILY)
            .text_size(px(scale.apply(tokens::typography::BODY.size)))
            .bg(rgb(palette.background))
            .text_color(rgb(palette.text))
            .children(content)
    }
}
impl ShellView {
    /// Everything under the root in Preparation: the cursor locator, the
    /// screen, the build strip and the one overlay layer.
    fn preparation_chrome(
        &mut self,
        screen: AnyElement,
        gutter: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let environment = self.environment;
        let scale = environment.preferences().scale;
        let palette = tokens::palette(environment.appearance());
        vec![
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(
                    self.cursor_locator
                        .map(|locator| self.cursor_locator_strip(locator, gutter)),
                )
                .child(screen)
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .gap(px(scale.apply(tokens::spacing::RELATED)))
                        .px(px(gutter))
                        .py(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
                        .border_t(px(tokens::border::SEPARATOR))
                        .border_color(rgb(palette.border))
                        .bg(rgb(palette.surface))
                        .text_size(px(scale.apply(tokens::typography::LABEL.size)))
                        .text_color(rgb(palette.text_muted))
                        .child(
                            div()
                                .debug_selector(|| "build-identity".into())
                                .child(self.build_identity),
                        )
                        .child(
                            div()
                                .debug_selector(|| "connection-status".into())
                                .child(Self::CONNECTION_STATUS),
                        ),
                )
                .child(self.overlays.clone().layer(environment, window, cx))
                .into_any_element(),
        ]
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::BUILD_IDENTITY;
    use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
    use std::cell::Cell;
    use ui::environment::InterfaceScale;

    mod journal_wiring;
    mod output_lifecycle_e2e;
    mod quit_confirmation;
    mod recovery_e2e;
    pub(crate) mod recovery_startup;

    /// Real key down/up pairs, because a primitive's own raw handlers are half
    /// of what the shell is composing.
    fn keys(cx: &mut VisualTestContext, keys: &str) {
        for key in keys.split_whitespace() {
            let keystroke = gpui::Keystroke::parse(key).unwrap();
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
            cx.run_until_parked();
        }
    }

    /// `debug_bounds` takes a `&'static str` and every selector here is built
    /// from a label, so a test leaks the handful of names it looks up.
    fn sel(text: String) -> &'static str {
        Box::leak(text.into_boxed_str())
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} should be on screen"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
    }

    fn open(cx: &mut TestAppContext) -> (gpui::Entity<ShellView>, &mut VisualTestContext) {
        cx.update(crate::init_ui).unwrap();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let shell = ShellView::new(BUILD_IDENTITY, window, cx);
            window.activate_window();
            window.focus(&shell.focus_handle, cx);
            shell
        });
        cx.simulate_resize(size(px(1920.0), px(1080.0)));
        cx.run_until_parked();
        (shell, cx)
    }

    /// The Diagnostics destination shows the Performance panel, and its button
    /// runs the Presenter bench in the background. The result lands in the
    /// panel when the run finishes.
    #[gpui::test]
    fn diagnostics_shows_the_performance_panel_and_runs_the_presenter_bench(
        cx: &mut TestAppContext,
    ) {
        let (shell, cx) = open(cx);
        assert!(cx.debug_bounds("diagnostics-panel").is_none());

        click(cx, "button-Diagnostics");
        shell.read_with(cx, |shell, _| {
            assert_eq!(shell.destination(), Destination::Diagnostics);
            assert!(matches!(
                shell.diagnostics.bench,
                diagnostics::BenchState::Idle
            ));
        });
        assert!(cx.debug_bounds("diagnostics-panel").is_some());
        assert!(cx.debug_bounds("renderer-status").is_some());
        assert!(cx.debug_bounds("latency-table").is_some());
        assert!(cx.debug_bounds("button-Run Presenter bench").is_some());

        click(cx, "button-Run Presenter bench");
        cx.run_until_parked();
        shell.read_with(cx, |shell, _| match &shell.diagnostics.bench {
            diagnostics::BenchState::Done(outcome) => {
                assert!(outcome.oracle_match, "bench diverged from the oracle");
            }
            other => panic!("bench should have finished, found {other:?}"),
        });
        assert!(cx.debug_bounds("bench-verdict").is_some());
    }

    /// The rail owns every global destination and the tabs own every local
    /// view — the hybrid hierarchy `MVP-PLAN.md` requires, walked end to end.
    #[gpui::test]
    fn the_rail_reaches_every_destination_and_tabs_reach_every_local_view(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        shell.read_with(cx, |shell, cx| {
            assert_eq!(shell.destination(), Destination::Masses);
            assert_eq!(shell.local_view(cx), Some("Upcoming"));
        });
        assert!(cx.debug_bounds("build-identity").is_some());
        assert!(cx.debug_bounds("connection-status").is_some());
        assert_eq!(ShellView::CONNECTION_STATUS, "Offline");

        for destination in Destination::PRIMARY
            .into_iter()
            .chain(Destination::ANCHORED)
        {
            click(cx, sel(format!("button-{}", destination.label())));
            shell.read_with(cx, |shell, _| assert_eq!(shell.destination(), destination));
            // The active treatment is a marker, not only a tint, and it is on
            // exactly one destination.
            for other in Destination::PRIMARY
                .into_iter()
                .chain(Destination::ANCHORED)
            {
                assert_eq!(
                    cx.debug_bounds(sel(format!("rail-active-{}", other.label())))
                        .is_some(),
                    other == destination,
                    "{} marked while {} is active",
                    other.label(),
                    destination.label()
                );
            }
            assert_eq!(
                cx.debug_bounds("shell-primary-list").is_some(),
                destination.has_primary_list(),
                "{} primary list",
                destination.label()
            );
            // The seam under the header is the header's own, so a destination
            // with no local views is still ruled off from what it shows. Only
            // the strip is conditional.
            assert!(
                cx.debug_bounds("workspace-header").is_some(),
                "{} has no header to rule it",
                destination.label()
            );
            assert_eq!(
                cx.debug_bounds("workspace-tabs").is_some(),
                !destination.local_views().is_empty(),
                "{} tab strip",
                destination.label()
            );
            for (index, view) in destination.local_views().iter().enumerate() {
                click(cx, sel(format!("tab-{index}")));
                shell.read_with(cx, |shell, cx| {
                    assert_eq!(shell.local_view(cx), Some(*view));
                });
            }
        }

        // Settings is the other half of the Interface scale AC: the same
        // preference the Ctrl keys change.
        click(cx, "button-Settings");
        click(cx, "row-Interface");
        click(cx, "button-150%");
        shell.read_with(cx, |shell, _| {
            assert_eq!(
                shell.environment().preferences().scale,
                InterfaceScale::Percent150
            );
        });
        assert!(cx.debug_bounds("setting-active-150%").is_some());
        keys(cx, "ctrl-0");
        // Every choice reserves the mark's slot, so taking one changes the mark
        // and not the line: the appearance choices wrap, and a choice that grew
        // when it was taken would shove its neighbours along and drop one to the
        // next row. Appearance is the half that can be picked without moving
        // every other measurement with it.
        fn appearances(cx: &mut VisualTestContext) -> [gpui::Point<gpui::Pixels>; 3] {
            ["System", "Light", "Dark"].map(|label| {
                cx.debug_bounds(sel(format!("button-{label}")))
                    .unwrap()
                    .origin
            })
        }
        let before = appearances(cx);
        click(cx, "button-Dark");
        assert!(
            cx.debug_bounds("setting-active-Dark").is_some(),
            "the picked appearance is marked"
        );
        assert_eq!(
            before,
            appearances(cx),
            "taking a choice moved the ones beside it"
        );
        click(cx, "button-System");
        shell.read_with(cx, |shell, _| {
            assert_eq!(
                shell.environment().preferences().scale,
                InterfaceScale::Percent100
            );
        });

        // Choirs is the Library's fourth view (Decision 278).
        click(cx, "button-Library");
        click(cx, "tab-3");
        shell.read_with(cx, |shell, cx| {
            assert_eq!(shell.local_view(cx), Some("Choirs"));
        });

        // A destination keeps the local view it was left on.
        click(cx, "button-Library");
        click(cx, "tab-2");
        click(cx, "button-Masses");
        click(cx, "button-Library");
        shell.read_with(cx, |shell, cx| {
            assert_eq!(shell.local_view(cx), Some("General Presentations"));
        });
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
    }

    /// `DESIGN.md` decides the rail's labels from effective width and Interface
    /// scale, and forbids whole-workspace horizontal scrolling at either
    /// qualified viewport — so the two are asserted together, on screen.
    #[gpui::test]
    fn the_rail_collapses_and_the_workspace_never_runs_past_the_window(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let mut seen_collapsed = false;
        let mut seen_expanded = false;
        for (width, height) in [(1366.0, 768.0), (1920.0, 1080.0)] {
            for scale in [
                InterfaceScale::Percent100,
                InterfaceScale::Percent125,
                InterfaceScale::Percent150,
                InterfaceScale::Percent175,
                InterfaceScale::Percent200,
            ] {
                cx.simulate_resize(size(px(width), px(height)));
                shell.update(cx, |shell, cx| {
                    shell.change_from_settings(EnvironmentChange::SetScale(scale), cx);
                });
                cx.run_until_parked();
                let collapsed = rail::collapsed(width, scale);
                seen_collapsed |= collapsed;
                seen_expanded |= !collapsed;
                let rail = cx.debug_bounds("shell-rail").unwrap();
                let reserved = px(if collapsed {
                    rail::collapsed_width(scale)
                } else {
                    scale.apply(rail::EXPANDED_WIDTH) + tokens::border::SEPARATOR
                });
                assert!(
                    rail.size.width <= reserved,
                    "the rail measures {}px against a reserve of {reserved:?} at {width} and {}%",
                    f32::from(rail.size.width),
                    scale.percent()
                );
                // ... and every row is the width of the rail, rather than of
                // its own label: seven fills at seven widths staggered down
                // the rail and took the icons off their shared edge with them.
                let mut widths = Vec::new();
                // The bug this pins: a rail narrower than its own labels
                // painted them straight past its edge, and only the hover fill
                // showed how far. Every destination has to end inside it.
                for destination in Destination::PRIMARY
                    .into_iter()
                    .chain(Destination::ANCHORED)
                {
                    let item = cx
                        .debug_bounds(sel(format!("button-{}", destination.label())))
                        .unwrap();
                    assert!(
                        item.right() <= rail.right(),
                        "{} runs {}px past the rail at {width} and {}%",
                        destination.label(),
                        f32::from(item.right() - rail.right()),
                        scale.percent()
                    );
                    widths.push(item.size.width);
                    // Collapsed there is no label to line the icons up with,
                    // so they sit in the middle of the rail rather than
                    // off-centre beside a marker.
                    if collapsed {
                        let offset = f32::from(item.center().x - rail.center().x).abs();
                        assert!(
                            offset <= 1.0,
                            "{} sits {offset}px off the centre of a collapsed rail at \
                             {width} and {}%",
                            destination.label(),
                            scale.percent()
                        );
                    }
                }
                assert!(
                    widths.windows(2).all(|pair| pair[0] == pair[1]),
                    "the rail rows measure {widths:?} at {width} and {}%",
                    scale.percent()
                );
                // The pill marks the current entry in both widths —
                // `MILESTONES.md` asks for a cue that is not the fill alone,
                // and a collapsed rail is no exception. It sits on the entry's
                // leading edge, centred on it, and is out of flow, which is
                // what leaves the icon centred above (Decision 300).
                let current = Destination::default().label();
                let pill = cx
                    .debug_bounds(sel(format!("rail-active-{current}")))
                    .unwrap_or_else(|| {
                        panic!(
                            "the rail marks where it is at {width} and {}%",
                            scale.percent()
                        )
                    });
                let entry = cx.debug_bounds(sel(format!("button-{current}"))).unwrap();
                assert_eq!(
                    pill.left(),
                    entry.left(),
                    "the pill is off the entry's edge at {width} and {}%",
                    scale.percent()
                );
                assert!(
                    f32::from(pill.center().y - entry.center().y).abs() <= 1.0,
                    "the pill is not centred on its entry at {width} and {}%",
                    scale.percent()
                );
                // The strip is a seam across the workspace: the first local
                // view starts on its edge, the rest meet it end to end, and
                // they stay on one line however narrow the workspace becomes —
                // a wrapped strip moves every tab under it.
                let strip = cx.debug_bounds("workspace-tabs").unwrap();
                let tabs: Vec<_> = (0..Destination::Masses.local_views().len())
                    .map(|i| cx.debug_bounds(sel(format!("tab-{i}"))).unwrap())
                    .collect();
                // On a row of its own the strip starts under the title.
                let title = cx.debug_bounds("workspace-title").unwrap();
                let start = if strip.top() >= title.bottom() {
                    title.left()
                } else {
                    strip.left()
                };
                assert_eq!(
                    tabs[0].left(),
                    start,
                    "the first local view is off its place at {width} and {}%",
                    scale.percent()
                );
                for pair in tabs.windows(2) {
                    assert_eq!(
                        pair[0].top(),
                        pair[1].top(),
                        "the local views wrapped at {width} and {}%",
                        scale.percent()
                    );
                    // One group gap apart, as the mockup's strip is: the
                    // underline, not a shared fill, says which one is open.
                    assert_eq!(
                        pair[1].left() - pair[0].right(),
                        px(scale.apply(tokens::spacing::GROUP)),
                        "the local views are not a group gap apart at {width} and {}%",
                        scale.percent()
                    );
                }
                for selector in ["shell-rail", "shell-workspace", "workspace-title"] {
                    let bounds = cx.debug_bounds(selector).unwrap();
                    assert!(
                        bounds.right() <= px(width),
                        "{selector} runs {}px past the window at {width} and {}%",
                        f32::from(bounds.right() - px(width)),
                        scale.percent()
                    );
                }
            }
        }
        assert!(
            seen_collapsed && seen_expanded,
            "the matrix has to exercise both rail states"
        );
    }

    /// A column of records is one collection the operator reads through, so the
    /// arrows move between its rows rather than leaving `Tab` as the only way
    /// down a list. Focus is compared against where clicking the same row puts
    /// it, which is the only thing that says *which* row the arrows reached.
    #[gpui::test]
    fn the_arrows_move_between_list_rows(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        // Masses lists real records; Transfer & Backup keeps the sample list.
        click(cx, "button-Transfer & Backup");
        let focused = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx));
        click(cx, "row-Transfer & Backup \u{b7} entry 3");
        let third = focused(cx);
        click(cx, "row-Transfer & Backup \u{b7} entry 1");
        let first = focused(cx);
        assert!(
            first.is_some() && first != third,
            "clicking a row focuses it"
        );
        shell.read_with(cx, |shell, _| assert_eq!(shell.selected_row(), Some(0)));

        cx.simulate_keystrokes("down down");
        cx.run_until_parked();
        assert_eq!(
            focused(cx),
            third,
            "two rows down from the first is the third"
        );

        cx.simulate_keystrokes("up up");
        cx.run_until_parked();
        assert_eq!(focused(cx), first, "and two back up is where it started");

        // Past either end the arrows leave the list through the surrounding
        // tab order rather than wrapping or sticking, and the selection stays
        // where the operator left it.
        keys(cx, "up");
        assert_ne!(focused(cx), first, "Up past the first row leaves the list");
        shell.read_with(cx, |shell, _| assert_eq!(shell.selected_row(), Some(0)));
        click(cx, "row-Transfer & Backup \u{b7} entry 1");
        let mut prev = focused(cx);
        for _ in 0..7 {
            keys(cx, "down");
            let now = focused(cx);
            assert_ne!(now, prev, "Down walks one row at a time");
            prev = now;
        }
        shell.read_with(cx, |shell, _| assert_eq!(shell.selected_row(), Some(0)));
        keys(cx, "down");
        assert_ne!(focused(cx), prev, "Down past the last row leaves the list");
        shell.read_with(cx, |shell, _| assert_eq!(shell.selected_row(), Some(0)));
    }

    /// `DESIGN.md` owes every visually truncated value its full text on pointer
    /// hover as well as to AccessKit. The row's title and detail both truncate,
    /// and so do the workspace, viewer, and editor titles, none of which is a
    /// control that would carry a tooltip on its own.
    #[gpui::test]
    fn a_truncated_value_reveals_its_full_text_to_the_pointer(cx: &mut TestAppContext) {
        /// Rests the pointer on one element and reports where its tooltip
        /// landed. Reporting the bounds rather than only their presence is what
        /// makes the loop below bite: a tooltip that outlived the move to the
        /// next element would otherwise satisfy every iteration after the first.
        fn rest_on(
            cx: &mut VisualTestContext,
            selector: &'static str,
        ) -> Option<gpui::Bounds<gpui::Pixels>> {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} renders"));
            cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
            cx.executor()
                .advance_clock(ui::primitives::button::TOOLTIP_SHOW_DELAY);
            cx.run_until_parked();
            cx.debug_bounds("control-tooltip")
        }

        let (_, cx) = open(cx);
        click(cx, "button-Transfer & Backup");
        click(cx, "row-Transfer & Backup \u{b7} entry 1");
        // A value that does not truncate says nothing, which is also what says
        // the reveals below are `truncated`'s doing rather than something the
        // shell shows everywhere.
        let mut previous = rest_on(cx, "connection-status");
        assert!(previous.is_none(), "an untruncated value offers no tooltip");
        for selector in [
            "row-Transfer & Backup \u{b7} entry 1",
            "workspace-title",
            "viewer-title",
        ] {
            let tooltip = rest_on(cx, selector);
            assert!(
                tooltip.is_some() && tooltip != previous,
                "{selector} truncates without offering its own full text"
            );
            previous = tooltip;
        }
        click(cx, "button-Open");
        let tooltip = rest_on(cx, "editor-title");
        assert!(
            tooltip.is_some() && tooltip != previous,
            "the editor title truncates without offering its full text"
        );
    }

    /// More local views than the strip is wide is the case a wrapped strip got
    /// wrong: the overflow dropped onto a second line and moved every tab under
    /// it. They stay on one line and the strip scrolls across instead, which
    /// makes it a bounded scrolling surface like any other and so gives it the
    /// shared indicator.
    #[gpui::test]
    fn a_strip_too_narrow_for_its_local_views_scrolls_across(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        click(cx, "button-Library");
        // Narrower than either qualified viewport on purpose: the strip has to
        // hold up wherever the operator drags the window to, not only where the
        // matrix measures it.
        cx.simulate_resize(size(px(800.0), px(600.0)));
        shell.update(cx, |shell, cx| {
            shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
        });
        cx.run_until_parked();

        let strip = cx.debug_bounds("workspace-tabs").unwrap();
        let tabs: Vec<_> = (0..Destination::Library.local_views().len())
            .map(|i| cx.debug_bounds(sel(format!("tab-{i}"))).unwrap())
            .collect();
        assert!(
            tabs.last().unwrap().right() > strip.right(),
            "this is only the overflow case while the views outrun the strip"
        );
        for pair in tabs.windows(2) {
            assert_eq!(pair[0].top(), pair[1].top(), "the local views wrapped");
        }
        assert!(
            cx.debug_bounds("scroll-indicator-local-views").is_some(),
            "a strip with more views than it can show reports its position"
        );
    }

    /// Entering and leaving a focused editor is the one transition that takes
    /// the workspace away and gives it back, so everything the operator was in
    /// the middle of has to survive it — including where the keyboard was.
    #[gpui::test]
    fn a_focused_editor_returns_the_destination_local_view_selection_and_invoker(
        cx: &mut TestAppContext,
    ) {
        let (shell, cx) = open(cx);
        // Masses keeps its local view while the sample list is used.
        click(cx, "tab-1"); // Masses · History
        click(cx, "button-Transfer & Backup");
        click(cx, "row-Transfer & Backup · entry 2");
        shell.read_with(cx, |shell, _| assert_eq!(shell.selected_row(), Some(1)));
        assert!(cx.debug_bounds("viewer-title").is_some());
        // A row carries its classifiers inline, which is what the shape is for.
        assert!(cx.debug_bounds("badge-Easter").is_some());

        // A short window makes the list too long for its column; it does not
        // make the rows shorter. Squeezing them closed is what left the
        // indicator with nothing to report.
        let tall = cx
            .debug_bounds("row-Transfer & Backup \u{b7} entry 1")
            .unwrap();
        assert!(cx.debug_bounds("scroll-indicator-primary-list").is_none());
        cx.simulate_resize(size(px(1366.0), px(420.0)));
        cx.run_until_parked();
        let short = cx
            .debug_bounds("row-Transfer & Backup \u{b7} entry 1")
            .unwrap();
        assert_eq!(
            short.size.height, tall.size.height,
            "a row keeps its own height when the window shortens"
        );
        assert!(
            cx.debug_bounds("scroll-indicator-primary-list").is_some(),
            "the list overflows instead, and says so"
        );
        cx.simulate_resize(size(px(1920.0), px(1080.0)));
        cx.run_until_parked();

        click(cx, "button-Open");
        cx.run_until_parked();
        shell.read_with(cx, |shell, _| {
            assert_eq!(
                shell.editing().map(SharedString::as_ref),
                Some("Transfer & Backup · entry 2")
            );
        });
        assert!(cx.debug_bounds("focused-editor").is_some());
        // The whole screen, not a pane: the list and the rail give way to the
        // entity, and come back with it.
        for absent in [
            "shell-primary-list",
            "shell-rail",
            "rail-active-Transfer & Backup",
        ] {
            assert!(
                cx.debug_bounds(absent).is_none(),
                "{absent} survived into a focused editor"
            );
        }

        click(cx, "button-Back to Transfer & Backup");
        cx.run_until_parked();
        shell.read_with(cx, |shell, _| {
            assert_eq!(shell.destination(), Destination::TransferAndBackup);
            assert_eq!(shell.selected_row(), Some(1));
            assert!(shell.editing().is_none());
        });
        assert!(cx.debug_bounds("shell-primary-list").is_some());
        assert!(
            cx.debug_bounds("rail-active-Transfer & Backup").is_some(),
            "Back returns the whole screen the operator left"
        );

        // The invoker got the keyboard back: Enter alone reopens the editor.
        keys(cx, "enter");
        shell.read_with(cx, |shell, _| {
            assert!(
                shell.editing().is_some(),
                "returning left focus on the control the editor was opened from"
            );
        });
        click(cx, "button-Back to Transfer & Backup");
        click(cx, "button-Masses");
        shell.read_with(cx, |shell, cx| {
            assert_eq!(shell.local_view(cx), Some("History"));
        });
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
    }

    /// The active row's marker is a quad the size of the whole row, drawn over
    /// the control it marks, so the one thing it must not do is take the
    /// pointer. Nothing else covers this: every other rail click in these tests
    /// lands on a row that is not the active one, and clicking the active one
    /// asserts nothing, because opening the destination it is already on is a
    /// no-op either way.
    /// Decision 301: one pill per rail travels to the new destination in
    /// `160ms` rather than jumping, while the destination itself changes at
    /// once. The current entry shows its icon alone and keeps its label as
    /// its name, so its label fades out but stays in the layout.
    #[gpui::test]
    fn the_rail_pill_travels_to_the_new_destination(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let masses = cx.debug_bounds("button-Masses").unwrap();
        let library = cx.debug_bounds("button-Library").unwrap();
        click(cx, "button-Library");
        shell.read_with(cx, |shell, _| {
            assert_eq!(
                shell.destination(),
                Destination::Library,
                "input is never delayed"
            );
        });
        settle(cx, tokens::motion::STANDARD_DURATION_MS / 4);
        let flying = cx.debug_bounds("rail-active-Library").unwrap();
        assert!(
            flying.center().y > masses.center().y && flying.center().y < library.center().y,
            "the pill is between the two entries a quarter of the way through"
        );
        settle(cx, tokens::motion::STANDARD_DURATION_MS);
        let landed = cx.debug_bounds("rail-active-Library").unwrap();
        assert!(f32::from(landed.center().y - library.center().y).abs() <= 1.0);
        // The entry keeps its height: its label is still laid out under the
        // icon, only transparent.
        assert_eq!(
            cx.debug_bounds("button-Library").unwrap().size,
            library.size
        );
        assert!(cx.debug_bounds("rail-label-Library").is_some());
    }

    /// Decision 302: a header's height depends on the workspace width only.
    /// Masses and Library carry different actions, Settings has no tabs, and
    /// all of their header rows are the same height; the selected tab's
    /// underline sits on the header's bottom edge and travels to a new tab.
    #[gpui::test]
    fn headers_keep_their_height_and_the_underline_sits_on_the_edge(cx: &mut TestAppContext) {
        let (_shell, cx) = open(cx);
        let row = |cx: &mut VisualTestContext| cx.debug_bounds("workspace-header-row").unwrap();
        let masses = row(cx);
        let header = cx.debug_bounds("workspace-header").unwrap();
        let underline = cx.debug_bounds("tab-underline").unwrap();
        assert_eq!(
            underline.bottom(),
            header.bottom() - px(tokens::border::SEPARATOR),
            "the underline sits on the header's edge"
        );
        let first = cx.debug_bounds("tab-0").unwrap();
        assert_eq!(
            (underline.left(), underline.size.width),
            (first.left(), first.size.width)
        );

        click(cx, "tab-2");
        settle(cx, tokens::motion::STANDARD_DURATION_MS / 4);
        let flying = cx.debug_bounds("tab-underline").unwrap();
        let third = cx.debug_bounds("tab-2").unwrap();
        assert!(
            flying.left() > first.left() && flying.left() < third.left(),
            "the underline travels rather than jumping"
        );
        settle(cx, tokens::motion::STANDARD_DURATION_MS);
        let landed = cx.debug_bounds("tab-underline").unwrap();
        assert_eq!(
            (landed.left(), landed.size.width),
            (third.left(), third.size.width)
        );

        for destination in ["Library", "Settings"] {
            click(cx, sel(format!("button-{destination}")));
            assert_eq!(
                row(cx).size.height,
                masses.size.height,
                "{destination}'s header row is not the height of Masses'"
            );
        }
    }

    /// Decision 302: whatever the destination, the Interface scale and the
    /// window, the header keeps its title and every control inside the window,
    /// also while the parish library can't be read and **Present** waits on the
    /// startup check. A narrow one puts the tabs under the title and shrinks
    /// the backup reminder to its icon.
    #[gpui::test]
    fn every_header_control_stays_inside_the_window(cx: &mut TestAppContext) {
        const REMINDER: &str = "button-No backup in 9 days \u{b7} 46 changes";
        let (shell, cx) = open(cx);
        for troubled in [false, true] {
            if troubled {
                let why = "The parish library couldn't be opened because another copy of \
                           Ordo is using it.";
                let store = cx.new(|cx| LibraryStore::unavailable(why, cx));
                shell.update_in(cx, |shell, window, cx| {
                    shell.set_library_store(store, window, cx);
                    shell.hold_present(cx);
                });
            }
            let present = if troubled {
                "button-Checking last session\u{2026}"
            } else {
                "button-Present"
            };
            for (width, height) in [(1366.0, 768.0), (1920.0, 1080.0)] {
                for scale in [
                    InterfaceScale::Percent100,
                    InterfaceScale::Percent150,
                    InterfaceScale::Percent200,
                ] {
                    cx.simulate_resize(size(px(width), px(height)));
                    shell.update(cx, |shell, cx| {
                        shell.change_from_settings(EnvironmentChange::SetScale(scale), cx);
                    });
                    cx.run_until_parked();
                    for destination in Destination::PRIMARY
                        .into_iter()
                        .chain(Destination::ANCHORED)
                    {
                        click(cx, sel(format!("button-{}", destination.label())));
                        let views = destination.local_views().len();
                        for view in 0..views.max(1) {
                            if views > 0 {
                                click(cx, sel(format!("tab-{view}")));
                            }
                            let at = format!(
                                "{} view {view} at {width} and {}%, troubled: {troubled}",
                                destination.label(),
                                scale.percent()
                            );
                            // What the header of this page holds beside its
                            // title, its tabs and **Present**.
                            let own: &[&str] = match (destination, view) {
                                (Destination::Masses, 3) => &["templates-new"],
                                (Destination::Masses, _) => &["header-new-celebration", REMINDER],
                                (Destination::Themes, _) => &["themes-create"],
                                (Destination::Library, 1 | 2) => &[],
                                _ => &["button-Inspector"],
                            };
                            let tabs = (0..views).map(|tab| sel(format!("tab-{tab}")));
                            let shown = ["workspace-title", present]
                                .into_iter()
                                .chain(own.iter().copied())
                                .chain(tabs);
                            for control in shown {
                                let bounds = cx
                                    .debug_bounds(control)
                                    .unwrap_or_else(|| panic!("{control} is missing on {at}"));
                                assert!(
                                    bounds.left() >= px(0.0) && bounds.right() <= px(width),
                                    "{control} is outside the window on {at}: {bounds:?}"
                                );
                            }
                            let title = cx.debug_bounds("workspace-title").unwrap();
                            assert!(
                                title.size.width >= px(scale.apply(48.0)),
                                "the title is squeezed out on {at}"
                            );
                            let narrow =
                                f32::from(cx.debug_bounds("shell-workspace").unwrap().size.width)
                                    < scale.apply(NARROW_WORKSPACE);
                            if narrow && let Some(tabs) = cx.debug_bounds("workspace-tabs") {
                                assert!(
                                    tabs.top() >= title.bottom(),
                                    "tabs beside the title on {at}"
                                );
                            }
                            if let Some(reminder) = cx.debug_bounds(REMINDER) {
                                assert_eq!(
                                    reminder.size.width == reminder.size.height,
                                    narrow || troubled,
                                    "the reminder on {at}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// The Masses header carries the backup reminder (Decision 198), which
    /// opens Transfer & Backup.
    #[gpui::test]
    fn the_backup_reminder_in_the_masses_header_opens_transfer_and_backup(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        click(cx, "button-No backup in 9 days \u{b7} 46 changes");
        shell.read_with(cx, |shell, _| {
            assert_eq!(shell.destination(), Destination::TransferAndBackup);
        });
    }

    /// Decision 301: the content beneath the header enters after a change, a
    /// new destination rising and a new tab sliding in from the side moved
    /// towards, while the header itself stays still.
    #[gpui::test]
    fn the_page_enters_beneath_a_header_that_stays_still(cx: &mut TestAppContext) {
        let (_shell, cx) = open(cx);
        let page = |cx: &mut VisualTestContext| cx.debug_bounds("workspace-page").unwrap();
        let rest = page(cx);
        let header = cx.debug_bounds("workspace-header").unwrap();

        click(cx, "button-Library");
        settle(cx, tokens::motion::STANDARD_DURATION_MS / 4);
        assert!(
            page(cx).top() > rest.top(),
            "a new destination rises into place"
        );
        assert_eq!(
            cx.debug_bounds("workspace-header").unwrap().top(),
            header.top()
        );
        settle(cx, tokens::motion::STANDARD_DURATION_MS);
        assert_eq!(page(cx).origin, rest.origin);

        click(cx, "tab-2");
        settle(cx, tokens::motion::STANDARD_DURATION_MS / 4);
        assert!(
            page(cx).left() > rest.left(),
            "moving right, the view comes in from the right"
        );
        settle(cx, tokens::motion::STANDARD_DURATION_MS);
        click(cx, "tab-0");
        settle(cx, tokens::motion::STANDARD_DURATION_MS / 4);
        assert!(
            page(cx).left() < rest.left(),
            "moving left, it comes in from the left"
        );
        settle(cx, tokens::motion::STANDARD_DURATION_MS);
        assert_eq!(page(cx).origin, rest.origin);
    }

    #[gpui::test]
    fn general_presentations_show_an_empty_state_not_invented_records(cx: &mut TestAppContext) {
        let (_shell, cx) = open(cx);
        click(cx, "button-Library");
        click(cx, "tab-2");
        assert!(
            cx.debug_bounds("row-General Presentations \u{b7} entry 1")
                .is_none(),
            "General Presentations shows an invented record"
        );
        assert!(cx.debug_bounds("reusable-empty").is_some());
    }

    #[gpui::test]
    fn the_active_rails_marker_does_not_take_the_pointer(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        click(cx, "button-Transfer & Backup");
        shell.read_with(cx, |shell, _| {
            assert_eq!(shell.destination(), Destination::TransferAndBackup);
        });
        let row = cx.update(|window, cx| window.focused(cx));
        assert!(row.is_some(), "clicking a rail row focuses it");
        // Off the rail without leaving the destination, so the marker is still
        // over the row about to be clicked again.
        click(cx, "row-Transfer & Backup \u{b7} entry 1");
        assert_ne!(
            cx.update(|window, cx| window.focused(cx)),
            row,
            "the list took the keyboard"
        );
        click(cx, "button-Transfer & Backup");
        assert_eq!(
            cx.update(|window, cx| window.focused(cx)),
            row,
            "the active row's marker swallowed the pointer"
        );
    }

    #[gpui::test]
    fn settings_actions_shortcuts_and_presenter_use_the_environment_transition(
        cx: &mut TestAppContext,
    ) {
        let (shell, cx) = open(cx);

        cx.dispatch_action(UseDarkAppearance);
        cx.dispatch_action(EnterPresenter);
        cx.dispatch_action(LeavePresenter);
        cx.dispatch_action(OpenSongs);
        keys(cx, "ctrl-= ctrl-= ctrl-- ctrl-0");

        shell.read_with(cx, |shell, cx| {
            assert_eq!(shell.destination(), Destination::Library);
            assert_eq!(shell.local_view(cx), Some("Songs"));
            let environment = shell.environment();
            assert_eq!(
                environment.preferences().appearance,
                PreparationAppearance::Dark
            );
            assert_eq!(environment.preferences().scale, InterfaceScale::Percent100);
            assert_eq!(
                environment.mode(),
                ui::environment::OperatorMode::Preparation
            );
            assert_eq!(
                environment.appearance(),
                ui::environment::ResolvedAppearance::Dark
            );
        });
    }

    #[gpui::test]
    fn startup_restore_merges_with_changes_without_saving_defaults(cx: &mut TestAppContext) {
        cx.update(ui::init).unwrap();
        let saved = Rc::new(Cell::new(None));
        let (shell, cx) = cx.add_window_view({
            let saved = saved.clone();
            move |window, cx| {
                let shell = ShellView::with_preferences(
                    BUILD_IDENTITY,
                    UiPreferences::default(),
                    Some(Rc::new(move |preferences| saved.set(Some(preferences)))),
                    window,
                    cx,
                );
                window.focus(&shell.focus_handle, cx);
                shell
            }
        });

        cx.dispatch_action(IncreaseInterfaceScale);
        assert_eq!(saved.get(), None);

        shell.update(cx, |shell, cx| {
            shell.finish_preferences_restore(
                Some(UiPreferences {
                    appearance: PreparationAppearance::Dark,
                    scale: InterfaceScale::Percent175,
                    ..Default::default()
                }),
                cx,
            );
        });

        let expected = UiPreferences {
            appearance: PreparationAppearance::Dark,
            scale: InterfaceScale::Percent125,
            ..Default::default()
        };
        shell.read_with(cx, |shell, _| {
            assert_eq!(shell.environment().preferences(), expected);
            assert!(!shell.preferences_restore_pending);
        });
        assert_eq!(saved.get(), Some(expected));
    }

    /// Plays a surface's enter or exit motion, which is what actually mounts
    /// or unmounts it. Same shape as the `ui` lab harness.
    fn settle(cx: &mut VisualTestContext, duration: u16) {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(duration.into()));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    /// The T0.3 milestone path through the production shell.
    ///
    /// `MILESTONES.md` T0.3 E2E, second half: launch `ordo`, navigate from
    /// the expanded Masses rail to Library/Songs and its local views, and
    /// verify the same primitive behavior holds in the shell without
    /// whole-workspace horizontal scroll.
    ///
    /// Rail and tab navigation arrive by pointer here — the keyboard half of
    /// the milestone is the lab path exercising the same primitives — while
    /// list movement, surface dismissal, and scale changes arrive by
    /// keyboard. Focus return and containment are asserted at both milestone
    /// viewports.
    #[gpui::test]
    fn the_milestone_shell_path_holds_primitive_behavior_without_workspace_scroll(
        cx: &mut TestAppContext,
    ) {
        let (shell, cx) = open(cx);
        // The milestone starts expanded: 1920x1080 at 100% never collapses
        // the rail.
        shell.read_with(cx, |shell, cx| {
            assert_eq!(shell.destination(), Destination::Masses);
            assert_eq!(shell.local_view(cx), Some("Upcoming"));
        });
        assert!(!rail::collapsed(1920.0, InterfaceScale::Percent100));
        for selector in ["shell-rail", "shell-workspace", "workspace-title"] {
            let bounds = cx.debug_bounds(selector).unwrap();
            assert!(
                bounds.right() <= px(1920.0),
                "{selector} escapes the expanded workspace"
            );
        }

        // Expanded Masses to Library/Songs and through every Library view.
        click(cx, "button-Library");
        shell.read_with(cx, |shell, cx| {
            assert_eq!(shell.destination(), Destination::Library);
            assert_eq!(shell.local_view(cx), Some("Songs"));
        });
        for (index, view) in Destination::Library.local_views().iter().enumerate() {
            click(cx, sel(format!("tab-{index}")));
            shell.read_with(cx, |shell, cx| {
                assert_eq!(shell.local_view(cx), Some(*view));
            });
            let workspace = cx.debug_bounds("shell-workspace").unwrap();
            assert!(
                workspace.right() <= px(1920.0),
                "the workspace scrolls past the window on {view}"
            );
        }

        // The same list primitives as the lab, by keyboard: arrows move focus
        // between rows without changing the selection.
        click(cx, "button-Transfer & Backup");
        click(cx, "row-Transfer & Backup \u{b7} entry 1");
        let first = cx.update(|window, cx| window.focused(cx));
        assert!(first.is_some(), "clicking a row focuses it");
        shell.read_with(cx, |shell, _| assert_eq!(shell.selected_row(), Some(0)));
        keys(cx, "down");
        let second = cx.update(|window, cx| window.focused(cx));
        assert!(
            second.is_some() && second != first,
            "Down moves to the next row by keyboard"
        );
        shell.read_with(cx, |shell, _| {
            assert_eq!(
                shell.selected_row(),
                Some(0),
                "moving focus selects nothing"
            )
        });
        keys(cx, "up");
        assert_eq!(
            cx.update(|window, cx| window.focused(cx)),
            first,
            "Up returns by keyboard"
        );

        // The same overlay primitives as the lab: the Inspector slideover
        // opens, Tab stays inside, and Escape closes it with focus back on
        // its invoker — proven by Enter reopening it alone.
        click(cx, "button-Inspector");
        settle(cx, tokens::motion::OVERLAY_OPEN_DURATION_MS);
        let inspector = cx.debug_bounds("overlay-Inspector").unwrap();
        assert!(
            inspector.right() <= px(1920.0),
            "the slideover stays inside the expanded window"
        );
        keys(cx, "tab");
        assert!(
            cx.debug_bounds("overlay-Inspector").is_some(),
            "Tab does not escape the slideover"
        );
        keys(cx, "escape");
        settle(cx, tokens::motion::OVERLAY_CLOSE_DURATION_MS);
        assert!(
            cx.debug_bounds("overlay-Inspector").is_none(),
            "Escape closes the slideover"
        );
        keys(cx, "enter");
        settle(cx, tokens::motion::OVERLAY_OPEN_DURATION_MS);
        assert!(
            cx.debug_bounds("overlay-Inspector").is_some(),
            "Enter alone reopens it, so focus returned to its invoker"
        );
        keys(cx, "tab");
        keys(cx, "escape");
        settle(cx, tokens::motion::OVERLAY_CLOSE_DURATION_MS);
        assert!(
            cx.debug_bounds("overlay-Inspector").is_none(),
            "Escape closes the reopened slideover"
        );

        // The milestone's switch: 1366x768 at 200% collapses the rail but
        // never scrolls the workspace past the window, and navigation still
        // works collapsed.
        cx.simulate_resize(size(px(1366.0), px(768.0)));
        shell.update(cx, |shell, cx| {
            shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
        });
        cx.run_until_parked();
        assert!(rail::collapsed(1366.0, InterfaceScale::Percent200));
        for selector in ["shell-rail", "shell-workspace", "workspace-title"] {
            let bounds = cx.debug_bounds(selector).unwrap();
            assert!(
                bounds.right() <= px(1366.0),
                "{selector} escapes the collapsed workspace"
            );
        }
        assert!(
            cx.debug_bounds("scroll-indicator-primary-list").is_some(),
            "the taller list reports its overflow at 200%"
        );
        click(cx, "button-Masses");
        shell.read_with(cx, |shell, cx| {
            assert_eq!(shell.destination(), Destination::Masses);
            assert_eq!(shell.local_view(cx), Some("Upcoming"));
        });
    }

    /// Everything the preparation workspace remembers, as plain values.
    #[derive(Debug, PartialEq)]
    struct Preparation {
        destination: Destination,
        selected_row: Option<usize>,
        local_view: Option<&'static str>,
        /// list, viewer, editor and Masses index scroll offsets.
        scrolls: [gpui::Point<gpui::Pixels>; 4],
        masses_group_folded: bool,
        masses_search: gpui::SharedString,
    }

    /// The Celebration whose group the preparation tests fold.
    fn folded_celebration() -> domain::identity::CelebrationId {
        domain::identity::CelebrationId::from_entity(crate::songs::store::fresh_entity())
    }

    fn preparation_state(shell: &ShellView, cx: &App) -> Preparation {
        let masses = shell.masses.read(cx);
        Preparation {
            destination: shell.destination,
            selected_row: shell.selected_row,
            local_view: shell.local_view(cx),
            scrolls: [
                shell.list_scroll.handle().offset(),
                shell.viewer_scroll.handle().offset(),
                shell.editor_scroll.handle().offset(),
                masses.scroll().handle().offset(),
            ],
            masses_group_folded: masses.any_folded(),
            masses_search: masses.search.value(cx),
        }
    }

    fn windows_open(cx: &mut VisualTestContext) -> usize {
        cx.update(|_, cx| cx.windows().len())
    }

    fn fullscreen(cx: &mut VisualTestContext) -> bool {
        cx.update(|window, _| window.is_fullscreen())
    }

    /// The app binds the Presenter's keys: with the shell set up exactly as
    /// `NativeRuntime` sets it up, a key moves Preview after Present. Before
    /// this, only the lab and the tests bound them, so every Presenter key
    /// was dead in the app while clicks still worked.
    #[gpui::test]
    fn presenter_keys_work_in_the_app(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        click(cx, "button-Present");
        let preview = |shell: &gpui::Entity<ShellView>, cx: &mut VisualTestContext| {
            shell.read_with(cx, |shell, cx| {
                let presenter = shell.presenter().expect("the Presenter is mounted");
                presenter.read(cx).engine().state().preview()
            })
        };
        let start = preview(&shell, cx);
        keys(cx, "right");
        assert_ne!(preview(&shell, cx), start, "Right moves Preview");
    }

    /// Entering Presenter Mode renders only the Presenter in the same window,
    /// in native full-screen, with output disabled and no second window.
    /// Leaving through Exit Presenter brings the preparation workspace back
    /// exactly as it was, and the window out of full-screen.
    #[gpui::test]
    fn presenter_mode_enters_and_leaves_the_same_window_with_preparation_untouched(
        cx: &mut TestAppContext,
    ) {
        let (shell, cx) = open(cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.selected_row = Some(4);
            shell
                .list_scroll
                .handle()
                .set_offset(gpui::point(px(0.0), px(-120.0)));
            shell
                .viewer_scroll
                .handle()
                .set_offset(gpui::point(px(0.0), px(-75.0)));
            shell
                .editor_scroll
                .handle()
                .set_offset(gpui::point(px(0.0), px(-33.0)));
            shell.masses.update(cx, |masses, cx| {
                masses
                    .scroll()
                    .handle()
                    .set_offset(gpui::point(px(0.0), px(-18.0)));
                masses.fold_celebration(folded_celebration(), cx);
                masses.search.set_value("advent", window, cx);
            });
            cx.notify();
        });
        cx.run_until_parked();
        let before = shell.read_with(cx, preparation_state);
        assert_eq!(before.selected_row, Some(4));
        assert_eq!(before.local_view, Some("Upcoming"));
        assert_eq!(before.scrolls[2], gpui::point(px(0.0), px(-33.0)));
        assert!(before.masses_group_folded);
        assert_eq!(before.masses_search, "advent");
        assert!(cx.debug_bounds("workspace-header").is_some());
        assert!(!fullscreen(cx));

        click(cx, "button-Present");

        shell.read_with(cx, |shell, cx| {
            assert!(shell.presenter_mode().is_presenter());
            let presenter = shell.presenter().expect("the Presenter is mounted");
            assert_eq!(
                presenter.read(cx).engine().state().live(),
                presentation::state::LiveState::OutputDisabled
            );
        });
        assert!(fullscreen(cx), "entry switches the window to full-screen");
        assert_eq!(windows_open(cx), 1, "no output or second operator window");
        assert!(cx.debug_bounds("presenter-header").is_some());
        assert!(cx.debug_bounds("workspace-header").is_none());
        assert!(cx.debug_bounds("build-identity").is_none());
        let during = shell.read_with(cx, preparation_state);
        assert_eq!(during, before, "the preparation fields are not touched");

        click(cx, "header-exit-presenter");

        shell.read_with(cx, |shell, _| {
            assert!(!shell.presenter_mode().is_presenter());
            assert!(shell.presenter().is_none());
        });
        assert!(!fullscreen(cx), "exit toggles full-screen back");
        assert_eq!(windows_open(cx), 1);
        assert!(cx.debug_bounds("workspace-header").is_some());
        assert!(cx.debug_bounds("presenter-header").is_none());
        let after = shell.read_with(cx, preparation_state);
        assert_eq!(after, before);
        let focused = cx.update(|window, cx| {
            shell.read_with(cx, |shell, _| {
                shell.focus_handle.contains_focused(window, cx)
            })
        });
        assert!(focused, "focus returns to the shell");
    }
}
