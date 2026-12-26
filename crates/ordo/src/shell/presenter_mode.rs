//! Entering and leaving Presenter Mode in the one main window (T1.6a WP1).
//!
//! The shell entity stays alive the whole time. Entering builds a
//! [`PresenterView`], switches the window to native full-screen, and the
//! shell's root renders the Presenter in place of the preparation chrome.
//! Every preparation field (destination, selections, scroll handles, the
//! Masses index) is left alone, so leaving renders the same chrome from the
//! same state. Nothing is serialized and nothing is rebuilt (Decision 203).
//!
//! The Presenter never calls back into the shell directly: it emits
//! `ExitRequested` and the shell subscribes.

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use gpui::{AppContext as _, Bounds, Context, Entity, Pixels, Window, WindowBounds};
use platform::presenter_mode::{PresenterMode, RestoreBounds, WindowRestore};
use presentation::{
    journal::{JournalRecorder, SessionIdentity, WrittenAt},
    snapshot_reader::{DirectorySource, LoadedSnapshot, SnapshotLoadError, read_snapshot},
    state::Millis,
};
use ui::{
    environment::{EnvironmentChange, UiPreferences},
    overlay::Toast,
};

use super::{ShellView, StartupCheck};
use crate::{
    history,
    presenter::{
        PresenterView,
        session_header::exit::{ExitRequested, JournalMoment, SessionHooks},
    },
    recovery::{JournalWriter, RecoveredSession, StartupRecovery, new_session_id},
};

/// How long a pending startup check may run before the Present button says
/// what it is waiting for. Shorter waits just look disabled, so nothing flashes.
const CHECK_INDICATOR_DELAY: Duration = Duration::from_millis(150);

/// How long the startup check may hold Present back. A stuck disk must never
/// block Mass, so past this Present unlocks and the check is logged as lost.
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);

fn restore_bounds(bounds: Bounds<Pixels>) -> RestoreBounds {
    RestoreBounds::new(
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    )
}

/// GPUI's window state as the platform crate's plain copy of it.
fn window_restore(bounds: WindowBounds) -> WindowRestore {
    match bounds {
        WindowBounds::Windowed(bounds) => WindowRestore::Windowed(restore_bounds(bounds)),
        WindowBounds::Maximized(bounds) => WindowRestore::Maximized(restore_bounds(bounds)),
        WindowBounds::Fullscreen(bounds) => WindowRestore::Fullscreen(restore_bounds(bounds)),
    }
}

/// The Presenter's hooks for one journaled session: a fresh session id, a
/// recorder owned by the hook closure, and the writer that does the file work
/// on its own worker. The closure only builds points and sends them. `None`
/// (after saying why) when the snapshot directory is not valid UTF-8: the
/// journal records the path as text, and a lossy path could reopen a different
/// directory.
fn journal_hooks(
    writer: JournalWriter,
    snapshot: &LoadedSnapshot,
    directory: &std::path::Path,
) -> Option<SessionHooks> {
    let Some(source_dir) = directory.to_str() else {
        eprintln!(
            "recovery journal off for this session: the snapshot directory is not valid UTF-8"
        );
        return None;
    };
    let identity = SessionIdentity::of(new_session_id(), snapshot, source_dir);
    let recorder = Rc::new(RefCell::new(JournalRecorder::new(identity)));
    Some(SessionHooks {
        journal: Rc::new(move |engine, display, moment| {
            let written_at = || {
                let seconds = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs());
                WrittenAt::from_unix_seconds(seconds)
            };
            let mut recorder = recorder.borrow_mut();
            match moment {
                JournalMoment::Changed => {
                    if let Some(point) = recorder.observe(engine, display, written_at) {
                        writer.record(point);
                    }
                }
                JournalMoment::Ended => {
                    if let Some(point) = recorder.end(engine, display, written_at) {
                        writer.end_session(point);
                    }
                }
            }
        }),
        ..SessionHooks::default()
    })
}

impl ShellView {
    /// The Presenter while the window is in Presenter Mode.
    pub fn presenter(&self) -> Option<&Entity<PresenterView>> {
        self.presenter.as_ref()
    }

    pub fn presenter_mode(&self) -> PresenterMode {
        self.mode
    }

    /// Start entering Presenter Mode. The snapshot is read on the background
    /// executor and the window changes only once it is in hand, so a slow
    /// read never blocks a frame and a failed one leaves Preparation as it was.
    pub(crate) fn enter_presenter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_presenter_with(false, window, cx);
    }

    /// [`Self::enter_presenter`], once the operator let the staged Mass Theme go
    /// for it when `staged_let_go`. Only this one entry knows of that.
    fn enter_presenter_with(
        &mut self,
        staged_let_go: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode.is_presenter()
            || self.presenter_load.is_some()
            || self.startup_check.is_pending()
        {
            return;
        }
        // What is typed in a creation form is asked about before the output.
        let shell = cx.weak_entity();
        let again = |staged_let_go| -> crate::masses::index::Then {
            let shell = shell.clone();
            Rc::new(move |window, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.enter_presenter_with(staged_let_go, window, cx);
                });
            })
        };
        let held = self.masses.update(cx, |masses, cx| {
            masses.keep_form(again(staged_let_go), window, cx)
        });
        let held = held
            || !staged_let_go
                && self.masses.update(cx, |masses, cx| {
                    masses.keep_staged_theme(again(true), window, cx)
                });
        if held {
            return;
        }
        // A Mass is saved before it is presented.
        let held = self.masses.update(cx, |masses, cx| {
            masses.flush_for_present(again(staged_let_go), window, cx)
        });
        if held {
            return;
        }
        // Unsaved Theme changes are asked about here, before the output.
        if self.themes.read(cx).unsaved(cx) {
            let shell = cx.weak_entity();
            self.leave_theme(
                Rc::new(move |window, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        shell.end_theme_visit(cx);
                        shell.enter_presenter_with(staged_let_go, window, cx);
                    });
                }),
                window,
                cx,
            );
            return;
        }
        // A named entry that is not stored is asked about here too.
        let unsaved = self
            .library_pages()
            .into_iter()
            .find(|page| page.unsaved(cx));
        if let Some(page) = unsaved {
            let again = again(staged_let_go);
            self.leave_library_page(page.as_ref(), again, window, cx);
            return;
        }
        // Pending lyric text is made durable before going live. Nothing waits
        // on it: Presenter Mode never opens a dialog over the output.
        if let Some(editor) = self.arrangement_editor.clone() {
            editor
                .update(cx, |editor, cx| editor.request_navigation(cx))
                .detach();
        }
        self.templates
            .update(cx, |templates, cx| templates.flush(cx));
        self.parish
            .update(cx, |parish, cx| parish.flush(window, cx));
        for page in self.library_pages() {
            page.flush(cx);
        }
        // Before the read starts, so nothing else competes with it.
        self.hold_readiness(true, cx);
        self.presenter_load = Some(cx.spawn_in(window, async move |this, cx| {
            // Finding the fixture touches the filesystem, so it runs with the
            // read, off the GPUI thread.
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let directory = crate::presenter::fixture_snapshot_dir();
                    let loaded = read_snapshot(&DirectorySource::new(&directory));
                    (loaded, directory)
                })
                .await;
            let (loaded, directory) = loaded;
            this.update_in(cx, |shell, window, cx| {
                shell.presenter_loaded(loaded, directory, staged_let_go, window, cx)
            })
            .ok();
        }));
    }

    pub(super) fn presenter_loaded(
        &mut self,
        loaded: Result<LoadedSnapshot, SnapshotLoadError>,
        directory: PathBuf,
        staged_let_go: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.presenter_load = None;
        self.hold_readiness(false, cx);
        // A change made while the snapshot was read is asked about, as before.
        let mut pages = self.library_pages().into_iter();
        let unsaved = self.themes.read(cx).unsaved(cx)
            || self.masses.read(cx).plan_unsaved(cx)
            || pages.any(|page| page.unsaved(cx));
        if unsaved {
            self.enter_presenter_with(staged_let_go, window, cx);
            return;
        }
        let snapshot = match loaded {
            Ok(snapshot) => Arc::new(snapshot),
            Err(error) => {
                self.overlays.notify(
                    Toast::failure(format!("The Presenter did not open: {error}")),
                    cx,
                );
                return;
            }
        };
        if staged_let_go {
            self.masses
                .update(cx, |masses, _| masses.drop_staged_theme());
        }
        self.open_presenter(snapshot, directory, window, cx);
    }

    /// Readiness gives way to a Presenter from the start of its loading until
    /// it is over or cancelled.
    pub(super) fn hold_readiness(&mut self, presenting: bool, cx: &mut Context<Self>) {
        self.readiness
            .update(cx, |store, cx| store.set_presenting(presenting, cx));
    }

    /// The runtime started the startup journal read: Present waits for its
    /// answer. After 150 ms the button says so, and after 5 s the check is
    /// given up so a stuck disk never blocks Mass.
    pub fn begin_startup_check(&mut self, cx: &mut Context<Self>) {
        // A recovered Presenter may follow.
        self.hold_readiness(true, cx);
        self.startup_check = StartupCheck::Pending { slow: false };
        self._startup_check_timers = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CHECK_INDICATOR_DELAY).await;
            let still_pending = this
                .update(cx, |shell, cx| {
                    if shell.startup_check.is_pending() {
                        shell.startup_check = StartupCheck::Pending { slow: true };
                        cx.notify();
                    }
                    shell.startup_check.is_pending()
                })
                .unwrap_or(false);
            if !still_pending {
                return;
            }
            cx.background_executor()
                .timer(CHECK_TIMEOUT - CHECK_INDICATOR_DELAY)
                .await;
            this.update(cx, |shell, cx| {
                if shell.startup_check.is_pending() {
                    eprintln!("ordo: startup recovery check timed out");
                    shell.end_startup_check(cx);
                }
            })
            .ok();
        }));
    }

    /// The check is over: Present unlocks and its timers are dropped.
    fn end_startup_check(&mut self, cx: &mut Context<Self>) {
        self.startup_check = StartupCheck::Done;
        self._startup_check_timers = None;
        if !self.mode.is_presenter() && self.presenter_load.is_none() {
            self.hold_readiness(false, cx);
        }
        cx.notify();
    }

    /// The startup read answered, or `None` when its worker is gone. Present
    /// unlocks in every case; `Found` reopens the Presenter, `Rejected`
    /// explains itself with one persistent toast, `Absent` does nothing.
    pub fn startup_recovery_arrived(
        &mut self,
        result: Option<StartupRecovery>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Some(StartupRecovery::Found(found)) => self.finish_startup_recovery(*found, window, cx),
            Some(StartupRecovery::Absent) => self.end_startup_check(cx),
            Some(StartupRecovery::Rejected(rejection)) => {
                self.end_startup_check(cx);
                if let Some(reason) = rejection.operator_reason() {
                    self.overlays.notify(
                        Toast::failure(format!(
                            "The last presentation couldn\u{2019}t be restored: {reason}. Ordo opened normally."
                        )),
                        cx,
                    );
                }
            }
            None => {
                eprintln!("ordo: the recovery worker stopped before the startup check answered");
                self.end_startup_check(cx);
            }
        }
    }

    /// The startup journal found a session to reopen (T1.7d). The Presenter
    /// opens directly through the same entry as an ordinary one, with no
    /// Preparation frame, dialog or toast, and then takes the recovered
    /// state. A Presenter that is already open or loading wins: the journal
    /// is dropped and logged. A live session never waits on a Theme edit:
    /// unsaved changes stay in the editor behind the Presenter.
    pub fn finish_startup_recovery(
        &mut self,
        found: RecoveredSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.end_startup_check(cx);
        if self.mode.is_presenter() || self.presenter_load.is_some() {
            eprintln!("ordo: recovered session dropped: the Presenter is already open");
            return;
        }
        let RecoveredSession {
            snapshot,
            recovery,
            directory,
            closed_at,
        } = found;
        let presenter = self.open_presenter(Arc::new(snapshot), directory, window, cx);
        presenter.update(cx, |view, cx| {
            view.recover_session(&recovery, closed_at.into(), window, cx)
        });
    }

    /// Enters Presenter Mode over `snapshot`: full-screen, the environment
    /// change, a journaled session under a new session id, the output on the
    /// factory's display source, and focus on the timeline.
    fn open_presenter(
        &mut self,
        snapshot: Arc<LoadedSnapshot>,
        directory: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PresenterView> {
        // History asked for while the snapshot was read must not open over the
        // Presenter.
        self.templates
            .update(cx, |templates, cx| templates.flush(cx));
        self.parish
            .update(cx, |parish, cx| parish.flush(window, cx));
        for page in self.library_pages() {
            page.flush(cx);
        }
        self.return_focus = window.focused(cx).map(|focus| focus.downgrade());
        let (mode, toggle_fullscreen) = self.mode.enter(window_restore(window.window_bounds()));
        self.mode = mode;
        if toggle_fullscreen {
            window.toggle_fullscreen();
        }
        self.change_environment(EnvironmentChange::EnterPresenter, false, cx);

        let started = Instant::now();
        let clock: Rc<dyn Fn() -> Millis> =
            Rc::new(move || Millis(started.elapsed().as_millis() as u64));
        let environment = self.environment;
        let display_source = self.display_source.clone();
        let save = self.save_preferences.clone();
        let hooks = self
            .journal
            .clone()
            .and_then(|writer| journal_hooks(writer, &snapshot, &directory));
        self.masses
            .update(cx, |masses, _| masses.set_presenting(true));
        // Recovery comes here without the read above.
        self.hold_readiness(true, cx);
        let presenter = cx.new(|cx| {
            let mut view = PresenterView::new(snapshot, clock, environment, window, cx);
            if let Some(hooks) = hooks {
                view.set_session_hooks(hooks);
            }
            if let Some(save) = save {
                view.set_save_preferences(save);
            }
            view.install_output((display_source)(), window, cx);
            view
        });
        self._presenter_exit = Some(cx.subscribe_in(
            &presenter,
            window,
            |shell, _, _: &ExitRequested, window, cx| shell.leave_presenter(window, cx),
        ));
        presenter.update(cx, |view, cx| view.focus_timeline(window, cx));
        cx.set_global(history::Presenting);
        self.presenter = Some(presenter.clone());
        cx.notify();
        presenter
    }

    /// Exit Presenter from outside the Presenter's own header. It takes the
    /// same guarded path as the header button, so a live session is never
    /// ended without the confirmation. With no Presenter it only cancels an
    /// entry still reading its snapshot.
    pub(crate) fn request_leave_presenter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.presenter.clone() {
            Some(presenter) => presenter.update(cx, |view, cx| view.request_exit(window, cx)),
            None => {
                self.presenter_load = None;
                self.hold_readiness(false, cx);
                self.change_environment(EnvironmentChange::LeavePresenter, false, cx);
            }
        }
    }

    /// Drop the Presenter and bring Preparation back as it was.
    fn leave_presenter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(presenter) = self.presenter.take() else {
            return;
        };
        self._presenter_exit = None;
        cx.remove_global::<history::Presenting>();
        self.masses
            .update(cx, |masses, _| masses.set_presenting(false));
        self.hold_readiness(false, cx);
        let cue_view = presenter.read(cx).cue_view();
        drop(presenter);

        let (mode, leave) = self.mode.leave();
        self.mode = mode;
        // GPUI's Windows backend remembers the placement full-screen replaced
        // and restores it itself, so toggling back is the whole restore.
        if leave.is_some_and(|leave| leave.toggle_fullscreen) {
            window.toggle_fullscreen();
        }
        self.change_environment(EnvironmentChange::LeavePresenter, false, cx);
        // Grid/List was chosen (and saved) inside the Presenter; keep the
        // shell's copy of the preferences in step so a later save keeps it.
        self.environment
            .apply(EnvironmentChange::SetPreferences(UiPreferences {
                cue_view,
                ..self.environment.preferences()
            }));

        match self.return_focus.take().and_then(|focus| focus.upgrade()) {
            Some(focus) => focus.focus(window, cx),
            None => window.focus(&self.focus_handle, cx),
        }
        cx.notify();
    }
}
