//! History: a slideover listing an entity's sessions of edits, a nested
//! read-only comparison of one revision with the current state, and the
//! whole-entity restore that comparison offers (T2.9, Decisions 6-12).
//!
//! The store read, the row building and the frame composition all run off the
//! GPUI thread; the view shows a quiet loading line meanwhile.

pub mod compare;
pub(crate) mod flow;
pub(crate) mod lines;
pub(crate) mod list;
pub mod model;
pub mod slides;
pub mod time;

#[cfg(test)]
mod tests;

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use domain::{
    identity::{ArrangementId, ChoirId, RevisionId, SongId},
    revisions::RevisionEntity,
    song_library::{
        SongDraft, SongWork, can_restore_arrangement_revision, can_restore_song_revision,
    },
};
use gpui::{App, AppContext as _, Context, Entity, FocusHandle, SharedString, Task, Window};
use storage::{HistoryRevision, RevisionContent};
use ui::overlay::{Overlay, OverlayHost, TwoStage};

use self::{
    compare::{ArrangementSide, ColumnTitles, CompareView, Sides},
    flow::{Chosen, Question, RestorableHistory, Restorer, Surfaces},
    list::{HistoryList, Item, ListParts},
    model::SessionRow,
    slides::SlideFrames,
};
use crate::{edit_session::NavigationGuard, songs::LibraryStore};

/// Set by the shell while the Presenter has the window. Histories are not
/// drawn then, so none takes the keyboard.
pub(crate) struct Presenting;

impl gpui::Global for Presenting {}

/// What History is of.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HistoryTarget {
    /// A Song work.
    Song(SongId),
    /// One Arrangement.
    Arrangement(ArrangementId),
}

impl HistoryTarget {
    fn entity(self) -> RevisionEntity {
        match self {
            Self::Song(id) => RevisionEntity::Song(id),
            Self::Arrangement(id) => RevisionEntity::Arrangement(id),
        }
    }
}

/// What the shell lends History: a hook that runs after a restore (or its
/// Undo) stood and both surfaces closed, so the shell can rebuild whatever
/// shows the entity, and a flush that settles any pending edit before an Undo
/// writes (an Undo must never overwrite text the operator typed since). `T` is
/// what the hook is told the restore was of.
#[derive(Clone)]
pub struct AfterRestore<T = HistoryTarget> {
    after: AfterHook<T>,
    flush: FlushHook,
    submitting: SubmitHook,
}

type AfterHook<T> = Rc<dyn Fn(T, RevisionId, &mut Window, &mut App) -> Option<SharedString>>;
type SubmitHook = Rc<dyn Fn(&mut App)>;
type FlushHook = Rc<dyn Fn(&mut Window, &mut App) -> Task<NavigationGuard>>;

impl<T: 'static> AfterRestore<T> {
    /// A hook with nothing to flush.
    pub fn new(after: impl Fn(T, &mut Window, &mut App) + 'static) -> Self {
        Self::keeping(move |of, window, cx| {
            after(of, window, cx);
            true
        })
    }

    /// [`Self::new`] for a screen that can hold edits made while the restore
    /// was running: `after` answers `false` when it kept them instead of
    /// showing what was restored, which History then says.
    pub fn keeping(after: impl Fn(T, &mut Window, &mut App) -> bool + 'static) -> Self {
        Self::saying(move |of, _, window, cx| (!after(of, window, cx)).then(|| EDITS_KEPT.into()))
    }

    /// [`Self::new`] for a screen with its own words: `after` is also told the
    /// new head, and what it answers is said instead of the confirmation.
    pub fn saying(
        after: impl Fn(T, RevisionId, &mut Window, &mut App) -> Option<SharedString> + 'static,
    ) -> Self {
        Self {
            after: Rc::new(after),
            flush: Rc::new(|_, _| Task::ready(NavigationGuard::Proceed)),
            submitting: Rc::new(|_| {}),
        }
    }

    /// Runs just before a restore (or its Undo) is sent to the store.
    pub fn submitting(mut self, submitting: impl Fn(&mut App) + 'static) -> Self {
        self.submitting = Rc::new(submitting);
        self
    }

    /// Settles pending edits first; a `Blocked` flush stops the Undo.
    pub fn flushing(
        mut self,
        flush: impl Fn(&mut Window, &mut App) -> Task<NavigationGuard> + 'static,
    ) -> Self {
        self.flush = Rc::new(flush);
        self
    }

    fn run(
        &self,
        of: T,
        head: RevisionId,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<SharedString> {
        (self.after)(of, head, window, cx)
    }
}

/// The title of the History surface.
pub const TITLE: &str = "History";
/// The title of the comparison surface.
pub const COMPARE_TITLE: &str = "Compare revision";
/// The accessible name of the comparison's Back button.
pub const BACK_LABEL: &str = "Back to History";
/// The footer's Back button.
pub const BACK: &str = "Back";
/// The footer's first-stage action.
pub const RESTORE_THIS: &str = "Restore this revision";
/// The confirmation's safe answer.
pub const KEEP: &str = "Keep current";
/// The shown for the Current column when the head is under a minute old.
pub const SAVED_JUST_NOW: &str = "Saved just now";
/// "Choir A and Choir B", or "no choir": how both the restore and the archive
/// confirmation say which Choirs use an Arrangement.
pub(crate) fn choir_list(names: &[&str]) -> String {
    if names.is_empty() {
        "no choir".to_owned()
    } else {
        names.join(" and ")
    }
}
/// The refusal when nothing more specific is known.
pub const COULDNT_SAVE: &str = "Couldn't save.";
/// The toast when the operator edited while a restore was running, so the
/// screen kept the edit.
pub const EDITS_KEPT: &str = "You edited while the restore was running, so your lyrics were kept. \
                              The restored revision is in History.";
/// The toast when an Undo is held back by an edit that cannot be saved.
pub const UNDO_BLOCKED: &str = "Couldn\u{2019}t save, so Undo didn\u{2019}t run. Retry save first.";
/// The refusal when History itself could not be read.
pub const COULDNT_OPEN: &str = "Couldn't open History.";

/// Where the read stands.
pub(crate) enum Load {
    Loading,
    Ready,
    Failed(SharedString),
}

/// The History surface's state.
pub struct HistoryView {
    target: HistoryTarget,
    store: Entity<LibraryStore>,
    after_restore: AfterRestore,
    surfaces: Surfaces,
    load: Load,
    revisions: Vec<HistoryRevision>,
    sessions: Vec<SessionRow>,
    expanded: HashSet<usize>,
    /// The row the arrow keys are on; a row that vanished falls back to its session.
    active: Item,
    selected: Option<(usize, usize)>,
    focus: FocusHandle,
    frames: Entity<SlideFrames>,
    compare: Option<Entity<CompareView>>,
    /// The open comparison's footer; its confirmation restores through this view.
    stage: Option<TwoStage>,
    /// Set by a key that moved the active row, so it is scrolled into view.
    reveal: bool,
}

/// Opens History for one entity on the shell's overlay layer.
pub fn open_history(
    target: HistoryTarget,
    store: Entity<LibraryStore>,
    host: OverlayHost,
    after_restore: AfterRestore,
    window: &mut Window,
    cx: &mut App,
) {
    open(target, store, host, after_restore, window, cx);
}

/// [`open_history`], handing back the view so a test can read it.
fn open(
    target: HistoryTarget,
    store: Entity<LibraryStore>,
    host: OverlayHost,
    after_restore: AfterRestore,
    window: &mut Window,
    cx: &mut App,
) -> Entity<HistoryView> {
    let meta = meta_line(target, &store, cx);
    let view = cx.new(|cx| HistoryView {
        target,
        store: store.clone(),
        after_restore,
        surfaces: Surfaces::new(host),
        load: Load::Loading,
        revisions: Vec::new(),
        sessions: Vec::new(),
        expanded: HashSet::new(),
        active: Item::Session(0),
        selected: None,
        focus: cx.focus_handle().tab_stop(true),
        frames: cx.new(SlideFrames::new),
        compare: None,
        stage: None,
        reveal: false,
    });
    let footnote = if view.read(cx).song() {
        list::SONG_FOOTNOTE
    } else {
        list::ARRANGEMENT_FOOTNOTE
    };
    flow::open(&view, meta, footnote, window, cx);
    let read = store.update(cx, |store, cx| store.history(target.entity(), cx));
    flow::load(
        &view,
        read,
        |history, now, offset| model::rows(history, now, offset),
        window,
        cx,
    );
    view
}

/// "Arrangement · {label}" or "Song · {title}".
fn meta_line(target: HistoryTarget, store: &Entity<LibraryStore>, cx: &App) -> String {
    let library = store.read(cx).library();
    match target {
        HistoryTarget::Arrangement(id) => format!(
            "Arrangement \u{b7} {}",
            library.arrangement_label(id).unwrap_or_default()
        ),
        HistoryTarget::Song(id) => format!(
            "Song \u{b7} {}",
            library
                .song(id)
                .map(|song| song.title().to_owned())
                .unwrap_or_default()
        ),
    }
}

/// The Song's authored fields as a draft, for the Overview columns.
fn song_draft(song: &SongWork) -> SongDraft {
    SongDraft {
        title: song.title().to_owned(),
        aliases: song.aliases().to_vec(),
        original_attribution: song.original_attribution().map(str::to_owned),
        provenance: song.provenance().map(str::to_owned),
        rights_notes: song.rights_notes().map(str::to_owned),
        liturgical_moments: song.liturgical_moments().iter().cloned().collect(),
        occasions: song.occasions().iter().cloned().collect(),
    }
}

impl HistoryView {
    fn song(&self) -> bool {
        matches!(self.target, HistoryTarget::Song(_))
    }

    /// Opens the nested comparison for one revision.
    fn open_compare(&mut self, si: usize, ri: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self
            .sessions
            .get(si)
            .and_then(|session| session.revisions.get(ri))
            .map(|row| row.id)
        else {
            return;
        };
        let (Some(revision), Some(head)) = (
            self.revisions
                .iter()
                .find(|revision| revision.record.id == id),
            self.revisions.last(),
        ) else {
            return;
        };
        let (revision_id, head_id) = (revision.record.id, head.record.id);
        let (revision_created, head_created) = (revision.record.created_at, head.record.created_at);
        let now = ::time::OffsetDateTime::now_utc();
        let offset = time::local_offset();
        let at = time::when(revision_created, now, offset);
        let what = self.sessions[si].revisions[ri].what.clone();
        let day = time::day(revision_created, now, offset);
        let meta = format!(
            "{day} {} \u{b7} {what}",
            time::clock(revision_created, offset)
        );
        let current_time = if now.unix_timestamp() * 1_000 - head_created.millis() < 60_000 {
            SAVED_JUST_NOW.to_owned()
        } else {
            time::stamp(head_created, now, offset)
        };
        let revision_time = time::stamp(revision_created, now, offset);
        let (sides, choirs, can_restore) = {
            let library = self.store.read(cx).library();
            let choirs: HashMap<ChoirId, String> = library
                .choirs()
                .map(|choir| (choir.id(), choir.name().to_owned()))
                .collect();
            match (self.target, &revision.content) {
                (HistoryTarget::Arrangement(id), RevisionContent::Arrangement(content)) => {
                    let Ok(arrangement) = library.arrangement(id) else {
                        return;
                    };
                    let can = library
                        .arrangement_visibility(id)
                        .is_ok_and(can_restore_arrangement_revision);
                    (
                        Sides::Arrangement {
                            current: ArrangementSide {
                                details: arrangement.details(),
                                lyrics: arrangement.lyrics(),
                            },
                            revision: ArrangementSide {
                                details: content.details(),
                                lyrics: content.lyrics(),
                            },
                        },
                        choirs,
                        can,
                    )
                }
                (HistoryTarget::Song(id), RevisionContent::Song(content)) => {
                    let Ok(song) = library.song(id) else {
                        return;
                    };
                    (
                        Sides::Song {
                            current: song_draft(song),
                            revision: content.draft(),
                        },
                        choirs,
                        can_restore_song_revision(song),
                    )
                }
                _ => return,
            }
        };
        self.selected = Some((si, ri));
        let choir_text = match &sides {
            Sides::Arrangement { current, .. } => {
                let names: Vec<&str> = current
                    .details
                    .choirs
                    .iter()
                    .filter_map(|id| choirs.get(id).map(String::as_str))
                    .collect();
                choir_list(&names)
            }
            Sides::Song { .. } => String::new(),
        };
        let whole = if self.song() { "Song" } else { "Arrangement" };
        let message = if self.song() {
            "Only the Song\u{2019}s identity and metadata change; its Arrangements stay as they are. It becomes a new revision, so nothing in History is lost.".to_owned()
        } else {
            format!(
                "Used by {choir_text}. Mass-local copies and past Presentation snapshots don\u{2019}t change. It becomes a new revision, so nothing in History is lost."
            )
        };
        let compare = CompareView::new(
            sides,
            choirs,
            ColumnTitles::history(),
            (current_time, revision_time),
            self.frames.clone(),
            cx,
        );
        let question = Question {
            footer: format!("Read-only comparison \u{b7} restores the whole {whole}"),
            restore: RESTORE_THIS,
            title: format!("Restore the whole {whole} to {at}?"),
            message,
            confirm: format!("Restore entire {whole}"),
        };
        let chosen = Chosen {
            revision: revision_id,
            head: head_id,
            undoable: true,
            at,
        };
        let stage = flow::confirmation(question, chosen, can_restore, flow::restore_chosen, cx);
        self.compare = Some(compare.clone());
        let body = compare;
        let overlay = Overlay::slideover(COMPARE_TITLE)
            .wide()
            .back(BACK_LABEL)
            .description(meta)
            .body(move |environment, window, cx| {
                body.update(cx, |compare, cx| {
                    compare.render_body(environment, window, cx)
                })
            });
        flow::show_comparison(self, overlay, stage, window, cx);
    }

    /// Restores `revision` over `head`.
    #[cfg(test)]
    fn restore(
        &mut self,
        revision: RevisionId,
        head: RevisionId,
        at: String,
        stage: TwoStage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = Chosen {
            revision,
            head,
            undoable: true,
            at,
        };
        flow::restore(self, chosen, stage, window, cx);
    }
}

impl HistoryList for HistoryView {
    fn parts(&mut self) -> ListParts<'_> {
        ListParts {
            noun: "revision",
            load: &self.load,
            sessions: &self.sessions,
            expanded: &mut self.expanded,
            active: &mut self.active,
            reveal: &mut self.reveal,
            selected: self.selected,
            focus: &self.focus,
            host: &self.surfaces.host,
        }
    }

    fn open_revision(
        &mut self,
        session: usize,
        revision: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_compare(session, revision, window, cx);
    }
}

impl RestorableHistory for HistoryView {
    type Of = HistoryTarget;
    type Read = Vec<HistoryRevision>;

    fn surfaces(&mut self) -> &mut Surfaces {
        &mut self.surfaces
    }

    fn stage(&mut self) -> &mut Option<TwoStage> {
        &mut self.stage
    }

    fn restorer(&self) -> Restorer<HistoryTarget> {
        let store = self.store.clone();
        Restorer {
            of: self.target,
            write: Rc::new(move |revision, head, _, cx| {
                store.update(cx, |store, cx| store.restore_revision(revision, head, cx))
            }),
            after: self.after_restore.clone(),
        }
    }

    fn loaded(&mut self, read: Result<(Vec<HistoryRevision>, Vec<SessionRow>), SharedString>) {
        match read {
            Ok((history, rows)) => {
                self.revisions = history;
                self.sessions = rows;
                self.expanded = HashSet::from([0]);
                self.load = Load::Ready;
            }
            Err(message) => self.load = Load::Failed(message),
        }
    }

    fn comparison_closed(&mut self) {
        self.compare = None;
    }
}
