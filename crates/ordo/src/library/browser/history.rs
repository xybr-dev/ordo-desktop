//! A reusable entry's History: its sessions of edits, a read-only comparison of
//! one version with the current state in the kind's words, and restoring that
//! version whole (Decisions 6-12 and 140). The list and its rows are those of
//! Songs' History.

use std::{collections::HashSet, marker::PhantomData, rc::Rc};

use domain::{
    identity::{HistorySessionId, RevisionId, Timestamp},
    revisions::RevisionKind,
};
use gpui::{App, AppContext as _, Context, FocusHandle, SharedString, Task, WeakEntity, Window};
use storage::{NamedContent, PlanningHistoryEntry, PlanningRevision, StorageError};
use ui::overlay::{Overlay, OverlayHost, TwoStage};

use super::{Browser, EntryKind, Revisions, Source, Target, copy};
use crate::{
    edit_session::{NavigationGuard, SaveState},
    history::{
        AfterRestore, BACK_LABEL, Load, Presenting, SAVED_JUST_NOW,
        flow::{self, Chosen, Question, RestorableHistory, Restorer, Surfaces, Write},
        lines::Lines,
        list::{HistoryList, Item, ListParts},
        model::{Group, SessionRow, Words, rows_of},
        time,
    },
};

/// The line under the list.
const FOOTNOTE: &str =
    "Every saved change is kept. Select a version to compare it with the current entry.";
/// The title of the comparison.
const COMPARE_TITLE: &str = "Compare version";
/// The footer's first-stage action.
const RESTORE_THIS: &str = "Restore this version";
/// Why an archived entry offers no restore.
const ARCHIVED_NOTE: &str = "This entry is archived. Restore it from its page before restoring a \
                             version.";
const NO_DIFFERENCE: &str = "This version is the same as the current entry.";
const HEAD_UNREADABLE: &str = "The current version can\u{2019}t be read, so there is nothing to \
                               compare with. Restoring brings back this version.";
const STALE_HERE: &str = "This entry changed in the meantime. Close History and open it again.";
const UNDO_STALE: &str = "Nothing was undone: the entry changed after the restore.";
const EDITS_KEPT: &str =
    "History changed the entry while you were typing, so your latest words aren\u{2019}t saved.";

/// A refused restore, or its Undo, in words.
fn refusal(error: &StorageError, undoing: bool) -> SharedString {
    eprintln!("a Library entry was not restored: {error}");
    match error {
        StorageError::StaleRevision { .. } if undoing => UNDO_STALE.into(),
        StorageError::StaleRevision { .. } => STALE_HERE.into(),
        StorageError::Archived { .. } => ARCHIVED_NOTE.into(),
        _ => copy(error).into(),
    }
}

/// The History slideover of one entry.
struct EntryHistory<K: EntryKind> {
    id: K::Id,
    source: Rc<dyn Source<K>>,
    browser: WeakEntity<Browser<K>>,
    surfaces: Surfaces,
    load: Load,
    revisions: Revisions<K::Content>,
    sessions: Vec<SessionRow>,
    expanded: HashSet<usize>,
    active: Item,
    selected: Option<(usize, usize)>,
    focus: FocusHandle,
    reveal: bool,
    stage: Option<TwoStage>,
}

/// The words for an entry's revisions.
struct Chain<'a, K: EntryKind> {
    history: &'a [PlanningHistoryEntry<NamedContent<K::Content>>],
    now: ::time::OffsetDateTime,
    offset: ::time::UtcOffset,
    kind: PhantomData<K>,
}

impl<K: EntryKind> Chain<'_, K> {
    fn readable(&self, at: usize) -> Option<&PlanningRevision<NamedContent<K::Content>>> {
        self.history.get(at)?.revision.as_ref().ok()
    }

    fn by_id(&self, id: Option<RevisionId>) -> Option<&PlanningRevision<NamedContent<K::Content>>> {
        let entry = self.history.iter().find(|entry| Some(entry.id) == id)?;
        entry.revision.as_ref().ok()
    }

    fn line(&self, at: usize) -> String {
        let after = self.readable(at);
        let before = after.and_then(|after| self.by_id(after.parent));
        match (before, after) {
            (Some(before), Some(after)) => K::summary(&before.content, &after.content).to_owned(),
            _ => "Saved".to_owned(),
        }
    }

    /// The History session an edit belongs to.
    fn sitting(&self, at: usize) -> Option<HistorySessionId> {
        let revision = self.readable(at)?;
        match revision.kind {
            RevisionKind::Edit => revision.session,
            _ => None,
        }
    }

    /// The edits of one sitting group together; everything else, a damaged
    /// revision included, stands alone.
    fn groups(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = Vec::new();
        for at in 0..self.history.len() {
            let Some(own) = self.sitting(at) else {
                groups.push(Group::Event(at));
                continue;
            };
            match groups.last_mut() {
                Some(Group::Session(ats))
                    if ats
                        .last()
                        .is_some_and(|&last| self.sitting(last) == Some(own)) =>
                {
                    ats.push(at);
                }
                _ => groups.push(Group::Session(vec![at])),
            }
        }
        groups
    }
}

impl<K: EntryKind> Words for Chain<'_, K> {
    fn id(&self, at: usize) -> RevisionId {
        self.history[at].id
    }

    fn created_at(&self, at: usize) -> Option<Timestamp> {
        self.history[at].created_at
    }

    fn unreadable(&self, at: usize) -> bool {
        self.readable(at).is_none()
    }

    fn session(&self, ats: &[usize]) -> (&'static str, Vec<String>) {
        ("entry", ats.iter().map(|&at| self.line(at)).collect())
    }

    fn event(&self, at: usize) -> (String, String, String) {
        let Some(revision) = self.readable(at) else {
            return (
                "A version that can\u{2019}t be read".to_owned(),
                "Damaged".to_owned(),
                "This version can\u{2019}t be read".to_owned(),
            );
        };
        match revision.kind {
            RevisionKind::Creation => (
                "Created entry".to_owned(),
                "Creation".to_owned(),
                format!("Created {}", revision.content.name),
            ),
            RevisionKind::Restoration => {
                let from = self
                    .by_id(revision.restored_from)
                    .map(|from| time::when(from.created_at, self.now, self.offset));
                (
                    "Restored a version".to_owned(),
                    "Restore".to_owned(),
                    from.map_or_else(
                        || "Restored an earlier version".to_owned(),
                        |when| format!("Restored the version from {when}"),
                    ),
                )
            }
            _ => {
                let line = self.line(at);
                (line.clone(), "Manual edit".to_owned(), line)
            }
        }
    }
}

/// The rows of `history`, oldest first as storage returns it, newest first.
fn rows<K: EntryKind>(
    history: &[PlanningHistoryEntry<NamedContent<K::Content>>],
    now: ::time::OffsetDateTime,
    offset: ::time::UtcOffset,
) -> Vec<SessionRow> {
    let words = Chain::<K> {
        history,
        now,
        offset,
        kind: PhantomData,
    };
    rows_of(words.groups(), history.len(), &words, now, offset)
}

impl<K: EntryKind> HistoryList for EntryHistory<K> {
    fn parts(&mut self) -> ListParts<'_> {
        ListParts {
            noun: "version",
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
        self.compare(session, revision, window, cx);
    }
}

impl<K: EntryKind> RestorableHistory for EntryHistory<K> {
    type Of = ();
    type Read = Revisions<K::Content>;

    fn surfaces(&mut self) -> &mut Surfaces {
        &mut self.surfaces
    }

    fn stage(&mut self) -> &mut Option<TwoStage> {
        &mut self.stage
    }

    fn restorer(&self) -> Restorer<()> {
        let source = self.source.clone();
        let write: Write = Rc::new(move |revision, expected, undoing, cx| {
            let restored = source.restore(revision, expected);
            cx.spawn(async move |_| {
                let head = restored.await;
                head.map(|head| head.revision)
                    .map_err(|error| refusal(&error, undoing))
            })
        });
        let (id, host) = (self.id, self.surfaces.host.clone());
        let (showing, flushing) = (self.browser.clone(), self.browser.clone());
        let after = AfterRestore::saying(move |(), _, _, cx| {
            showing
                .update(cx, |browser, cx| browser.restored(id, cx))
                .unwrap_or(None)
        })
        // An earlier change's Undo is dead once the restore moves past it.
        .submitting(move |cx| host.dismiss_confirmations(cx))
        .flushing(move |_, cx| {
            flushing
                .update(cx, |browser, cx| browser.write_pending(id, cx))
                .unwrap_or_else(|_| Task::ready(NavigationGuard::Proceed))
        });
        Restorer {
            of: (),
            write,
            after,
        }
    }

    fn loaded(&mut self, read: Result<(Self::Read, Vec<SessionRow>), SharedString>) {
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
}

impl<K: EntryKind> EntryHistory<K> {
    /// Opens the nested comparison of one version with the current state.
    fn compare(&mut self, si: usize, ri: usize, window: &mut Window, cx: &mut Context<Self>) {
        let row = self
            .sessions
            .get(si)
            .and_then(|session| session.revisions.get(ri));
        let Some(row) = row else { return };
        let (id, what) = (row.id, row.what.clone());
        let entry = self.revisions.iter().find(|entry| entry.id == id);
        let (Some(version), Some(head)) = (
            entry.and_then(|entry| entry.revision.as_ref().ok()),
            self.revisions.last(),
        ) else {
            return;
        };
        let now = ::time::OffsetDateTime::now_utc();
        let offset = time::local_offset();
        let at = time::when(version.created_at, now, offset);
        let meta = format!(
            "{} {} \u{b7} {what}",
            time::day(version.created_at, now, offset),
            time::clock(version.created_at, offset)
        );
        let head_id = head.id;
        let current = head.revision.as_ref().ok();
        let archived = self
            .browser
            .upgrade()
            .is_some_and(|browser| browser.read(cx).is_archived(self.id));
        let when = current.map(|current| {
            let recent = now.unix_timestamp() * 1_000 - current.created_at.millis() < 60_000;
            let when = if recent {
                SAVED_JUST_NOW.to_owned()
            } else {
                time::stamp(current.created_at, now, offset)
            };
            format!("Current: {when}. This version: {meta}.")
        });
        let compared = match current {
            None => vec![HEAD_UNREADABLE.to_owned()],
            Some(current) if current.content == version.content => vec![NO_DIFFERENCE.to_owned()],
            Some(current) => K::differences(&version.content, &current.content),
        };
        let lines: Vec<String> = archived
            .then(|| ARCHIVED_NOTE.to_owned())
            .into_iter()
            .chain(when)
            .chain(compared)
            .collect();
        // A version like the current one has nothing to bring back.
        let offered = !archived && current.is_none_or(|current| current.content != version.content);
        let question = Question {
            footer: "Read-only comparison \u{b7} restores the whole entry".to_owned(),
            restore: RESTORE_THIS,
            title: format!("Restore the whole entry to {at}?"),
            message: "Mass plans keep the revision they use until someone updates them. It \
                      becomes a new version, so nothing in History is lost."
                .to_owned(),
            confirm: "Restore entire entry".to_owned(),
        };
        let chosen = Chosen {
            revision: id,
            head: head_id,
            undoable: current.is_some(),
            at,
        };
        self.selected = Some((si, ri));
        // Confirming sends the restore at once, so Keep has nothing to forget.
        let stage = flow::confirmation(question, chosen, offered, flow::restore_chosen, cx);
        let host = self.surfaces.host.clone();
        let lines = cx.new(|cx| Lines::new("entry-change", lines, host, cx));
        let focus = lines.read(cx).focus_handle();
        let overlay = Overlay::slideover(COMPARE_TITLE)
            .back(BACK_LABEL)
            .description(meta)
            .body(move |environment, window, cx| {
                lines.update(cx, |lines, cx| lines.render(environment, window, cx))
            });
        flow::show_comparison(self, overlay, stage, window, cx);
        focus.focus(window, cx);
    }
}

/// Opens History on the shell's overlay layer and reads it off the GPUI
/// thread.
fn open<K: EntryKind>(
    id: K::Id,
    description: String,
    source: Rc<dyn Source<K>>,
    host: OverlayHost,
    browser: WeakEntity<Browser<K>>,
    window: &mut Window,
    cx: &mut App,
) {
    let read = source.history(id);
    let view = cx.new(|cx| EntryHistory::<K> {
        id,
        source,
        browser,
        surfaces: Surfaces::new(host),
        load: Load::Loading,
        revisions: Vec::new(),
        sessions: Vec::new(),
        expanded: HashSet::new(),
        active: Item::Session(0),
        selected: None,
        focus: cx.focus_handle().tab_stop(true),
        reveal: false,
        stage: None,
    });
    flow::open(&view, description, FOOTNOTE, window, cx);
    let read = cx.spawn(async move |_| {
        read.await.map_err(|error| {
            eprintln!("a {} History was not read: {error}", K::TITLE);
            SharedString::default()
        })
    });
    flow::load(
        &view,
        read,
        |read, now, offset| rows::<K>(read, now, offset),
        window,
        cx,
    );
}

impl<K: EntryKind> Browser<K> {
    fn is_archived(&self, id: K::Id) -> bool {
        self.entry(id).map_or_else(
            || {
                self.listing
                    .damaged
                    .iter()
                    .any(|entry| entry.id == id && entry.archived)
            },
            |entry| entry.archived,
        )
    }

    /// Writes what is typed into `id`, if its editor is open.
    fn write_pending(&mut self, id: K::Id, cx: &mut Context<Self>) -> Task<NavigationGuard> {
        match self.open.as_ref().filter(|open| open.id == id) {
            Some(open) => open.saving.request_navigation(cx),
            None => Task::ready(NavigationGuard::Proceed),
        }
    }

    /// Opens the History of `id` once what is typed into it is written. A
    /// failed save stops it in words.
    pub(crate) fn show_history(&mut self, id: K::Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlays.depth(cx) > 0 {
            return;
        }
        let unwritten = self.unsettled(cx) && self.open.as_ref().is_some_and(|open| open.id == id);
        if !unwritten {
            self.open_history(id, window, cx);
            return;
        }
        let flush = self.write_pending(id, cx);
        // Given up with whatever else waits on a save, as when the Presenter
        // takes the window.
        self.departing = Some(cx.spawn_in(window, async move |this, cx| {
            let guard = flush.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.departing = None;
                if !this.shown || this.selected != Some(id) {
                    return;
                }
                if guard == NavigationGuard::Proceed {
                    this.open_history(id, window, cx);
                    return;
                }
                let held = this
                    .open
                    .as_ref()
                    .and_then(|open| open.saving.held_back(cx));
                if let Some(held) = held {
                    this.fail("History wasn\u{2019}t opened.", held, cx);
                }
            });
        }));
    }

    fn open_history(&mut self, id: K::Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlays.depth(cx) > 0 {
            return;
        }
        let description = format!("{} \u{b7} {}", K::NOUN, self.described(id));
        open(
            id,
            description,
            self.source.clone(),
            self.overlays.clone(),
            cx.weak_entity(),
            window,
            cx,
        );
    }

    /// A restore of `id`, or its Undo, stood. Its editor starts over from the
    /// restored version, so that Undo there can't bring older words back.
    /// Answers what to say when typed words are in the way.
    fn restored(&mut self, id: K::Id, cx: &mut Context<Self>) -> Option<SharedString> {
        if let Some(open) = self.open.as_ref().filter(|open| open.id == id) {
            if open.saving.state(cx) != SaveState::Saved {
                // Its words are over an old version, even once typed back.
                open.saving.overtaken();
                self.reload(cx);
                return Some(EDITS_KEPT.into());
            }
            self.close_editor(cx);
        }
        // A recovered entry takes the page that had the keyboard with it.
        let damaged = self.listing.damaged.iter().any(|entry| entry.id == id);
        if damaged && !cx.has_global::<Presenting>() {
            self.pending = Some(Target::Row(id));
        }
        self.reload(cx);
        None
    }
}
