//! One visit to an Arrangement's editor.
//!
//! The editor entity is created when the shell opens an Arrangement and
//! dropped when it closes, so a visit owns exactly one
//! [`EditSession`] and its History session id (Decision 15). An archived
//! Arrangement or Song gets no session at all: the frame is read-only and
//! nothing can be written.

use std::{collections::BTreeSet, rc::Rc};

use domain::{
    identity::{ArrangementId, OccurrenceId, SectionId},
    pagination::{slide_body, slides},
    revisions::RevisionEntity,
    song_library::{
        ArrangementLyrics, ArrangementReadiness, ReadinessState, readiness, selection_after_replace,
    },
};
use gpui::{App, AppContext, Context, Entity, ScrollHandle, Subscription, Task, Window};
use rendering::FrameCache;
use ui::{
    environment::UiEnvironment,
    overlay::OverlayHost,
    primitives::selection::{Choice, SelectionState, Tabs},
};

use super::{
    editor_pane::RETRY_TO_KEEP_EDITING,
    panes::{self, Panes},
    port::LyricsPort,
    view::{EDITOR_FRAME_CAPACITY, LyricsView},
};
use crate::{
    edit_session::{EditSession, EditSessionEvent, NavigationGuard, RevisionPort, SaveState},
    songs::{
        LibraryStore,
        sequence::{Item, SequenceSelection, SequenceView},
    },
    themes::{ParishTheme, parish_theme},
};

/// What Undo and Redo say while a commit is in flight.
pub(super) const STILL_SAVING: &str = "Still saving. Try again.";

/// The Arrangement editor's task tabs. Metadata is not a task: it lives in
/// Arrangement details.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskTab {
    /// Writing the sections (the default).
    Lyrics,
    /// The performance order.
    Sequence,
}

impl TaskTab {
    /// Every tab, in display order.
    pub const ALL: [TaskTab; 2] = [TaskTab::Lyrics, TaskTab::Sequence];

    /// The tab's visible name.
    pub fn label(self) -> &'static str {
        match self {
            Self::Lyrics => "Lyrics",
            Self::Sequence => "Sequence",
        }
    }
}

/// The editor of one Arrangement for one visit.
pub struct ArrangementEditor {
    arrangement: ArrangementId,
    store: Entity<LibraryStore>,
    /// `None` when the Arrangement or its Song is archived, or gone.
    session: Option<Entity<EditSession<ArrangementLyrics>>>,
    tabs: SelectionState,
    /// Selection, popover and focus requests of the Lyrics task.
    pub(super) lyrics: LyricsView,
    /// The selected occurrence and slide, shared by both tabs for the visit.
    /// Opening the Sequence the first time selects nothing, so an add appends.
    pub(crate) sequence_selection: Option<SequenceSelection>,
    /// The occurrences shown expanded this visit; never saved.
    pub(crate) expanded: BTreeSet<OccurrenceId>,
    /// Sections whose slides failed to compose, fed from `lyrics.frames`.
    pub(crate) unrenderable: BTreeSet<SectionId>,
    /// Focus handles and focus requests of the Sequence task.
    pub(crate) sequence: SequenceView,
    /// The editor body's scroll handle, given by the shell at each render.
    pub(crate) body: ScrollHandle,
    /// The content as of the last session event or render, so a replacement
    /// can say what it replaced.
    replaced_from: Option<ArrangementLyrics>,
    /// Redraw on every session event; dropped with the editor.
    _session_events: Option<Subscription>,
}

impl ArrangementEditor {
    /// An editor over `arrangement`, with a session when it is editable.
    pub fn new(
        arrangement: ArrangementId,
        store: Entity<LibraryStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        let tabs = SelectionState::new(
            TaskTab::ALL
                .iter()
                .map(|tab| Choice::new(tab.label()))
                .collect(),
            Some(0),
            cx,
        );
        let committed = editable_lyrics(&store, arrangement, cx);
        let session = committed.map(|committed| {
            let port: Rc<dyn RevisionPort<ArrangementLyrics>> = Rc::new(LyricsPort::new(
                store.downgrade(),
                arrangement,
                cx.to_async(),
            ));
            cx.new(|cx| {
                EditSession::new(
                    RevisionEntity::Arrangement(arrangement),
                    committed,
                    port,
                    cx,
                )
            })
        });
        let events = session.as_ref().map(|session| {
            cx.subscribe(session, |editor, session, event: &EditSessionEvent, cx| {
                let now = session.read(cx).content().clone();
                if matches!(event, EditSessionEvent::ContentReplaced) {
                    editor.lyrics.content_replaced();
                    if let Some(before) = editor.replaced_from.take() {
                        editor.reselect_after_replace(&before, &now);
                    }
                }
                editor.replaced_from = Some(now);
                cx.notify();
            })
        });
        let replaced_from = session
            .as_ref()
            .map(|session| session.read(cx).content().clone());
        let empty = committed_is_empty(&store, arrangement, cx);
        cx.observe_global::<ParishTheme>(Self::theme_changed)
            .detach();
        let mut lyrics = LyricsView::new(cx);
        lyrics.theme_generation = parish_theme(cx).generation();
        lyrics.focus_add_first = session.is_some() && empty;
        Self {
            arrangement,
            store,
            session,
            tabs,
            lyrics,
            sequence_selection: None,
            expanded: BTreeSet::new(),
            unrenderable: BTreeSet::new(),
            sequence: SequenceView::new(cx),
            body: ScrollHandle::new(),
            replaced_from,
            _session_events: events,
        }
    }

    /// Drops the frames and verdicts of the Theme before, so the next render
    /// asks for them again. Checks still running for it are cancelled.
    fn theme_changed(&mut self, cx: &mut Context<Self>) {
        let generation = parish_theme(cx).generation();
        if generation == self.lyrics.theme_generation {
            return;
        }
        self.lyrics.theme_generation = generation;
        self.lyrics.frames = FrameCache::new(EDITOR_FRAME_CAPACITY);
        self.lyrics.pending.clear();
        self.lyrics.failed.clear();
        self.lyrics.fits.clear();
        self.unrenderable.clear();
        cx.notify();
    }

    /// Whether the editor will place focus itself on arrival (an empty
    /// Arrangement focuses its Add first section action, and words asked for
    /// take the keyboard).
    pub fn wants_initial_focus(&self) -> bool {
        self.lyrics.focus_add_first || self.lyrics.focus_area
    }

    /// Opens on the words of `section` at its Slide `slide`, with the keyboard
    /// in them.
    pub fn show_words(&mut self, section: SectionId, slide: usize) {
        self.lyrics.selected = Some(section);
        self.lyrics.reload_slide = Some(slide);
        self.lyrics.focus_area = true;
    }

    /// The library store the editor reads.
    pub fn store(&self) -> &Entity<LibraryStore> {
        &self.store
    }

    /// The Arrangement being edited.
    pub fn arrangement(&self) -> ArrangementId {
        self.arrangement
    }

    /// The edit session, when the Arrangement is editable. A Lyrics view
    /// issues `text_edited`, `structural` and `focus_left` on it, and reloads
    /// its fields only on [`EditSessionEvent::ContentReplaced`].
    pub fn session(&self) -> Option<&Entity<EditSession<ArrangementLyrics>>> {
        self.session.as_ref()
    }

    /// Whether the frame is read-only (no session exists).
    pub fn is_read_only(&self) -> bool {
        self.session.is_none()
    }

    /// The header's save state; `None` for a read-only frame.
    pub fn save_state(&self, cx: &App) -> Option<SaveState> {
        self.session
            .as_ref()
            .map(|session| session.read(cx).save_state())
    }

    /// The selected task tab.
    pub fn tab(&self, cx: &App) -> TaskTab {
        match self.tabs.selected(cx) {
            Some(1) => TaskTab::Sequence,
            _ => TaskTab::Lyrics,
        }
    }

    /// Switches to the Sequence tab, as choosing it would.
    pub(crate) fn show_sequence_tab(&mut self, cx: &mut Context<Self>) {
        self.tabs.select(1, cx);
        cx.notify();
    }

    /// The scroll handle of the body the shell puts the main pane in.
    pub(crate) fn set_body_scroll(&mut self, handle: gpui::ScrollHandle) {
        self.body = handle;
    }

    /// The task tabs element; the caller supplies the surface it sits on and
    /// the redraw seam for what the tab shows.
    pub fn tabs(
        &self,
        surface: u32,
        environment: UiEnvironment,
        on_select: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Tabs {
        Tabs::new("editor-tabs", "Arrangement tasks", &self.tabs, environment)
            .on_surface(surface)
            .on_select(move |_, window, cx| on_select(window, cx))
    }

    /// The working content: the session's, or the stored content when the
    /// frame is read-only. `None` when the Arrangement is gone.
    pub fn content(&self, cx: &App) -> Option<ArrangementLyrics> {
        match &self.session {
            Some(session) => Some(session.read(cx).content().clone()),
            None => self
                .store
                .read(cx)
                .library()
                .arrangement(self.arrangement)
                .ok()
                .map(|arrangement| arrangement.lyrics()),
        }
    }

    /// Moves the Sequence selection to what a content replacement (Undo,
    /// Redo, leaving) leaves selectable, and forgets expanded occurrences that
    /// no longer exist.
    fn reselect_after_replace(&mut self, before: &ArrangementLyrics, after: &ArrangementLyrics) {
        let selected = self
            .sequence_selection
            .map(|selection| selection.occurrence);
        let next = selection_after_replace(before, after, selected);
        self.sequence_selection = match (next, self.sequence_selection) {
            (Some(next), Some(current)) if next == current.occurrence => Some(current),
            (Some(next), _) => Some(SequenceSelection::occurrence(next)),
            (None, _) => None,
        };
        self.expanded
            .retain(|id| after.occurrence_index(*id).is_some());
        // A Sequence stop that had focus keeps it on what is now selected:
        // the row that came back, the next one, or Add first occurrence.
        if self.sequence.shown
            && let Some(held) = self.sequence.last_focus
        {
            let (Item::Row(held) | Item::Child(held, _)) = held;
            let kept = next == Some(held) && after.occurrence_index(held).is_some();
            match next {
                Some(next) if !kept => {
                    self.sequence.focus_item = Some(Item::Row(next));
                }
                None if after.sequence.is_empty() => self.sequence.focus_add_first = true,
                _ => {}
            }
        }
    }

    /// Records a failed compose of the key, as the compose task does.
    #[cfg(test)]
    pub(crate) fn fail_frame(
        &mut self,
        key: super::navigator::FrameKey,
        content: &ArrangementLyrics,
    ) {
        self.lyrics.failed.insert(key.clone());
        self.lyrics
            .frames
            .insert(key, Err(rendering::UnavailableReason::DecodeFailed));
        self.refresh_unrenderable(content);
    }

    /// Whether a compose of this key failed and has not succeeded since.
    #[cfg(test)]
    pub(crate) fn is_failed(&self, key: &super::navigator::FrameKey) -> bool {
        self.lyrics.failed.contains(key)
    }

    /// Whether any compose is in flight or has failed.
    #[cfg(test)]
    pub(crate) fn composing_or_failed(&self) -> (bool, bool) {
        (
            !self.lyrics.pending.is_empty(),
            !self.lyrics.failed.is_empty(),
        )
    }

    /// The composed frame of this key, when it is held and composed.
    #[cfg(test)]
    pub(crate) fn frame_of(
        &mut self,
        key: &super::navigator::FrameKey,
    ) -> Option<std::sync::Arc<rendering::Frame>> {
        match self.lyrics.frames.peek(key) {
            Some(rendering::FrameEntry::Ready(frame)) => Some(frame.clone()),
            _ => None,
        }
    }

    /// Whether the slide with this key has been composed (successfully or not).
    #[cfg(test)]
    pub(crate) fn has_frame(&mut self, key: &super::navigator::FrameKey) -> bool {
        self.lyrics.frames.peek(key).is_some()
    }

    /// Re-reads which sections' slides failed to compose. A failure is
    /// remembered until the same slide composes again, even after its cache
    /// entry was evicted. Sections never composed are not listed: nothing is
    /// known about them yet.
    pub(crate) fn refresh_unrenderable(&mut self, content: &ArrangementLyrics) {
        self.unrenderable = content
            .sections
            .iter()
            .filter(|section| {
                slides(&section.lyrics).iter().any(|source| {
                    let key = (section.label.clone(), slide_body(&section.lyrics, source));
                    self.lyrics.failed.contains(&key)
                })
            })
            .map(|section| section.id)
            .collect();
    }

    /// What the header says about readiness: the domain's verdict on the
    /// working content. `None` when the Arrangement is gone.
    pub fn readiness(&self, cx: &App) -> Option<ArrangementReadiness> {
        self.content(cx).and_then(|content| self.verdict(&content))
    }

    /// The domain's verdict with what rendering knows. `None` rather than
    /// **Ready** while a sung slide is still being checked.
    fn verdict(&self, content: &ArrangementLyrics) -> Option<ArrangementReadiness> {
        let mut unrenderable = self.unrenderable.clone();
        unrenderable.extend(self.unmeasurable(content));
        let verdict = readiness(content, &unrenderable, &self.does_not_fit(content));
        (verdict.state != ReadinessState::Ready || !self.checking_sung(content)).then_some(verdict)
    }

    /// The header's readiness label, with its reason as tooltip and accessible
    /// description.
    pub fn readiness_label(
        &self,
        environment: UiEnvironment,
        cx: &App,
    ) -> Option<gpui::AnyElement> {
        let content = self.content(cx)?;
        let verdict = self.verdict(&content)?;
        Some(crate::songs::sequence::readiness::header_label(
            &content,
            &verdict,
            environment,
        ))
    }

    /// Marks the Sequence tab while sections exist and the Sequence is empty,
    /// and clears the mark otherwise. The marker sits inside the tab and its
    /// reason is the tab's accessible description.
    pub fn sync_tab_marker(&self, window: &mut Window, cx: &mut App) {
        let marked = self
            .content(cx)
            .is_some_and(|content| !content.sections.is_empty() && content.sequence.is_empty());
        let choices = TaskTab::ALL
            .iter()
            .map(|tab| {
                let choice = Choice::new(tab.label());
                if marked && *tab == TaskTab::Sequence {
                    choice.marker(crate::songs::sequence::readiness::EMPTY_SEQUENCE)
                } else {
                    choice
                }
            })
            .collect();
        self.tabs.set_choices(choices, window, cx);
    }

    /// Lets the editor open popovers, dialogs and toasts on the shell's one
    /// overlay layer.
    pub fn set_overlays(&mut self, overlays: OverlayHost) {
        self.lyrics.overlays = Some(overlays);
    }

    /// The three pane slots for the selected tab. `compact` omits the
    /// Sections and Inspector slots.
    pub fn panes(
        &mut self,
        compact: bool,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Panes {
        panes::build(self, compact, environment, window, cx)
    }

    /// Flushes pending text and resolves once everything is durable
    /// (`Proceed`) or a commit failed (`Blocked`). A read-only frame
    /// proceeds at once.
    pub fn request_navigation(&self, cx: &mut App) -> Task<NavigationGuard> {
        match &self.session {
            Some(session) => session.update(cx, |session, cx| session.request_navigation(cx)),
            None => Task::ready(NavigationGuard::Proceed),
        }
    }

    /// Retries a failed save.
    pub fn retry_save(&self, cx: &mut App) {
        if let Some(session) = &self.session {
            session.update(cx, |session, cx| session.retry_save(cx));
        }
    }

    /// Departure after a `Proceed`.
    pub fn leave(&self, cx: &mut App) {
        if let Some(session) = &self.session {
            session.update(cx, |session, cx| session.leave(cx));
        }
    }

    /// Departure after a `Blocked`, dropping what could not be saved.
    pub fn leave_without_saving(&self, cx: &mut App) {
        if let Some(session) = &self.session {
            session.update(cx, |session, cx| session.leave_without_saving(cx));
        }
    }

    /// Editor Undo (the registry's `Ctrl+Z`).
    pub fn undo(&mut self, cx: &mut App) {
        self.history_step(true, cx);
    }

    /// Editor Redo (the registry's `Ctrl+Y`).
    pub fn redo(&mut self, cx: &mut App) {
        self.history_step(false, cx);
    }

    /// One Undo or Redo. A refusal because a save is failing or in flight is
    /// said; having nothing to step to is not.
    fn history_step(&mut self, undo: bool, cx: &mut App) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let accepted = session.update(cx, |session, cx| {
            if undo {
                session.undo(cx)
            } else {
                session.redo(cx)
            }
        });
        let refused = match session.read(cx).save_state() {
            _ if accepted => None,
            SaveState::CouldntSave => Some(RETRY_TO_KEEP_EDITING),
            SaveState::Saving => Some(STILL_SAVING),
            SaveState::Saved => None,
        };
        match refused {
            Some(copy) => self.notify_history_refused(copy, cx),
            None => self.dismiss_last_toast_app(cx),
        }
    }
}

/// The stored lyrics when the Arrangement and its Song are both active.
fn editable_lyrics(
    store: &Entity<LibraryStore>,
    arrangement: ArrangementId,
    cx: &App,
) -> Option<ArrangementLyrics> {
    let library = store.read(cx).library();
    let found = library.arrangement(arrangement).ok()?;
    let song_active = library
        .song(found.song())
        .is_ok_and(|song| !song.is_archived());
    (!found.is_archived() && song_active).then(|| found.lyrics())
}

/// Whether the stored Arrangement has no sections.
fn committed_is_empty(store: &Entity<LibraryStore>, arrangement: ArrangementId, cx: &App) -> bool {
    store
        .read(cx)
        .library()
        .arrangement(arrangement)
        .is_ok_and(|found| found.lyrics().sections.is_empty())
}
