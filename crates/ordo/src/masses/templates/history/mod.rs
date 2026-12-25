//! A template's History: its sessions of edits, a read-only list of what
//! differs from the current state, and restoring a version whole (Decisions
//! 6-12 and 140). The list and its rows are those of Songs' History.

mod changes;

use std::{cell::Cell, collections::HashSet, rc::Rc};

use domain::{
    identity::{HistorySessionId, MassTemplateId, RevisionId},
    mass_planning::TemplateItemKind,
    revisions::RevisionKind,
};
use gpui::{
    App, AppContext as _, Context, Entity, EntityId, FocusHandle, SharedString, Task, WeakEntity,
    Window,
};
use storage::{MassTemplateContent, MassTemplateHistoryEntry, MassTemplateRevision};
use ui::overlay::{Overlay, OverlayHost, TwoStage};

use super::{
    TemplateLibrary,
    cards::DAMAGED,
    store::{LinkNames, RESTORE_STALE, TemplateWrite, TemplatesStore},
};
use crate::{
    edit_session::NavigationGuard,
    history::{
        AfterRestore, BACK_LABEL, COULDNT_SAVE, Load, SAVED_JUST_NOW,
        flow::{self, Chosen, Question, RestorableHistory, Restorer, Surfaces, Write},
        lines::Lines,
        list::{HistoryList, Item, ListParts},
        model::{Group, SessionRow, Words, rows_of},
        time,
    },
};

/// The line under the list.
pub(crate) const FOOTNOTE: &str =
    "Every saved change is kept. Select a version to compare it with the current template.";
/// The footer's first-stage action.
pub(crate) const RESTORE_THIS: &str = "Restore this version";
/// The confirmation's action.
pub(crate) const RESTORE_CONFIRM: &str = "Restore entire template";
/// Why an archived template offers no restore.
const ARCHIVED_NOTE: &str = "This template is archived. Choose Show archived, then Restore on \
                             its row, before restoring a version.";
/// Said instead of a list of differences.
const NO_DIFFERENCE: &str = "This version is the same as the current template.";
const HEAD_UNREADABLE: &str = "The current version can\u{2019}t be read, so there is nothing to \
                               compare with. Restoring brings back this version.";
/// The title of the comparison.
pub(crate) const COMPARE_TITLE: &str = "Compare version";
/// The toast when the template was edited while a restore was running.
pub(super) const EDITS_KEPT: &str = "The version was restored, but your latest changes aren\u{2019}t \
                                     saved. Reload template shows the restored version.";
/// The toast when the restore was written but the templates couldn't be read.
pub(super) const UNREAD: &str = "The version was restored, but the template couldn\u{2019}t be \
                                 read again.";
/// The refusal of an Undo whose head moved.
const UNDO_STALE: &str = "Nothing was undone: the template changed after the restore.";

/// What History is opened on.
pub(super) struct Request {
    pub id: MassTemplateId,
    pub name: Option<String>,
    pub store: Entity<TemplatesStore>,
    pub host: OverlayHost,
    pub library: WeakEntity<TemplateLibrary>,
}

/// The History slideover of one template.
pub(crate) struct TemplateHistory {
    id: MassTemplateId,
    store: Entity<TemplatesStore>,
    library: WeakEntity<TemplateLibrary>,
    surfaces: Surfaces,
    load: Load,
    revisions: Vec<MassTemplateHistoryEntry>,
    names: LinkNames,
    sessions: Vec<SessionRow>,
    expanded: HashSet<usize>,
    active: Item,
    selected: Option<(usize, usize)>,
    focus: FocusHandle,
    reveal: bool,
    stage: Option<TwoStage>,
}

/// Opens History on the shell's overlay layer and reads it off the GPUI
/// thread.
pub(super) fn open(request: Request, window: &mut Window, cx: &mut App) {
    let Request {
        id,
        name,
        store,
        host,
        library,
    } = request;
    let view = cx.new(|cx| TemplateHistory {
        id,
        store: store.clone(),
        library,
        surfaces: Surfaces::new(host),
        load: Load::Loading,
        revisions: Vec::new(),
        names: LinkNames::default(),
        sessions: Vec::new(),
        expanded: HashSet::new(),
        active: Item::Session(0),
        selected: None,
        focus: cx.focus_handle().tab_stop(true),
        reveal: false,
        stage: None,
    });
    let name = name.unwrap_or_else(|| DAMAGED.to_owned());
    let description = format!("Mass template \u{b7} {name}");
    flow::open(&view, description, FOOTNOTE, window, cx);
    let read = store.update(cx, |store, cx| store.history(id, cx));
    flow::load(
        &view,
        read,
        |read, now, offset| rows(&read.0, now, offset),
        window,
        cx,
    );
}

/// The words for a template's revisions.
struct Revisions<'a> {
    history: &'a [MassTemplateHistoryEntry],
    now: ::time::OffsetDateTime,
    offset: ::time::UtcOffset,
}

impl Revisions<'_> {
    fn readable(&self, at: usize) -> Option<&MassTemplateRevision> {
        self.history.get(at)?.revision.as_ref().ok()
    }

    fn by_id(&self, id: Option<RevisionId>) -> Option<&MassTemplateRevision> {
        let entry = self.history.iter().find(|entry| Some(entry.id) == id)?;
        entry.revision.as_ref().ok()
    }

    fn line(&self, at: usize) -> String {
        let after = self.readable(at);
        let before = after.and_then(|after| self.by_id(after.parent));
        match (before, after) {
            (Some(before), Some(after)) => {
                changes::summary(&before.content, &after.content).to_owned()
            }
            _ => "Several changes".to_owned(),
        }
    }
}

impl Words for Revisions<'_> {
    fn id(&self, at: usize) -> RevisionId {
        self.history[at].id
    }

    fn created_at(&self, at: usize) -> Option<domain::identity::Timestamp> {
        self.history[at].created_at
    }

    fn unreadable(&self, at: usize) -> bool {
        self.readable(at).is_none()
    }

    fn session(&self, ats: &[usize]) -> (&'static str, Vec<String>) {
        ("template", ats.iter().map(|&at| self.line(at)).collect())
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
                "Created template".to_owned(),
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

/// Consecutive edits of one editing session group together; everything else,
/// a damaged revision included, stands alone (Decision 140).
fn groups(history: &[MassTemplateHistoryEntry]) -> Vec<Group> {
    let session = |at: usize| -> Option<HistorySessionId> {
        let revision = history.get(at)?.revision.as_ref().ok()?;
        match revision.kind {
            RevisionKind::Edit => revision.session,
            _ => None,
        }
    };
    let mut groups: Vec<Group> = Vec::new();
    for at in 0..history.len() {
        let Some(own) = session(at) else {
            groups.push(Group::Event(at));
            continue;
        };
        match groups.last_mut() {
            Some(Group::Session(ats))
                if ats.last().is_some_and(|&last| session(last) == Some(own)) =>
            {
                ats.push(at);
            }
            _ => groups.push(Group::Session(vec![at])),
        }
    }
    groups
}

/// The rows of `history`, oldest first as storage returns it, newest first.
fn rows(
    history: &[MassTemplateHistoryEntry],
    now: ::time::OffsetDateTime,
    offset: ::time::UtcOffset,
) -> Vec<SessionRow> {
    let words = Revisions {
        history,
        now,
        offset,
    };
    rows_of(groups(history), history.len(), &words, now, offset)
}

impl HistoryList for TemplateHistory {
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

impl RestorableHistory for TemplateHistory {
    type Of = ();
    type Read = (Vec<MassTemplateHistoryEntry>, LinkNames);

    fn surfaces(&mut self) -> &mut Surfaces {
        &mut self.surfaces
    }

    fn stage(&mut self) -> &mut Option<TwoStage> {
        &mut self.stage
    }

    fn restorer(&self) -> Restorer<()> {
        let (id, store, library) = (self.id, self.store.clone(), self.library.clone());
        let write: Write = Rc::new(move |revision, expected, undoing, cx| {
            let write = TemplateWrite::Restore {
                id,
                revision,
                expected,
            };
            let task = store.update(cx, |store, cx| store.write(write, cx));
            cx.background_spawn(async move {
                match task.await {
                    Ok(written) => written.revision.ok_or_else(|| COULDNT_SAVE.into()),
                    Err(message) if undoing && message == SharedString::from(RESTORE_STALE) => {
                        Err(UNDO_STALE.into())
                    }
                    Err(message) => Err(message),
                }
            })
        });
        // The editor's changes when the write was sent: anything past them was
        // typed while it ran.
        let mark: Rc<Cell<Option<(EntityId, u64)>>> = Rc::default();
        let marking = (library.clone(), mark.clone());
        let showing = library.clone();
        let after = AfterRestore::saying(move |(), head, window, cx| {
            showing
                .update(cx, |library, cx| {
                    library.restored(id, mark.get(), head, window, cx)
                })
                .unwrap_or(None)
        })
        .submitting(move |cx| {
            let (library, mark) = &marking;
            let seen = library.update(cx, |library, cx| library.editor_mark(id, cx));
            mark.set(seen.ok().flatten());
        })
        .flushing(move |_, cx| {
            library
                .update(cx, |library, cx| library.flush_editor(id, cx))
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
            Ok(((history, names), rows)) => {
                self.revisions = history;
                self.names = names;
                self.sessions = rows;
                self.expanded = HashSet::from([0]);
                self.load = Load::Ready;
            }
            Err(message) => self.load = Load::Failed(message),
        }
    }
}

impl TemplateHistory {
    /// Opens the nested comparison of one revision with the current state.
    fn compare(&mut self, si: usize, ri: usize, window: &mut Window, cx: &mut Context<Self>) {
        let row = self
            .sessions
            .get(si)
            .and_then(|session| session.revisions.get(ri));
        let Some(row) = row else { return };
        let (id, what) = (row.id, row.what.clone());
        let entry = self.revisions.iter().find(|entry| entry.id == id);
        let (Some(revision), Some(head)) = (
            entry.and_then(|entry| entry.revision.as_ref().ok()),
            self.revisions.last(),
        ) else {
            return;
        };
        let now = ::time::OffsetDateTime::now_utc();
        let offset = time::local_offset();
        let at = time::when(revision.created_at, now, offset);
        let meta = format!(
            "{} {} \u{b7} {what}",
            time::day(revision.created_at, now, offset),
            time::clock(revision.created_at, offset)
        );
        let head_id = head.id;
        let current = head.revision.as_ref().ok();
        let store = self.store.read(cx);
        let list = store.list();
        let record = list.templates.iter().find(|r| r.template.id() == self.id);
        let archived = record.map_or_else(
            || {
                list.damaged
                    .iter()
                    .any(|damaged| damaged.id == self.id && damaged.is_archived)
            },
            |record| record.template.is_archived(),
        );
        // Restoring never gives the role back, which matters when the language
        // has no holder of it.
        let unheld = record.and_then(|record| {
            let language = record.template.language();
            let held = store
                .templates()
                .templates()
                .any(|t| t.is_fallback() && t.language() == language);
            (!held).then_some(language)
        });
        let names = |kind: &TemplateItemKind| match kind {
            TemplateItemKind::Song { arrangement } => store.arrangement_label(*arrangement, cx),
            TemplateItemKind::ResponsePrayer { entry } => self.names.responses.get(entry).cloned(),
            TemplateItemKind::GeneralPresentation { entry } => {
                self.names.presentations.get(entry).cloned()
            }
            _ => None,
        };
        let current_line = current.map(|current| {
            let recent = now.unix_timestamp() * 1_000 - current.created_at.millis() < 60_000;
            let when = if recent {
                SAVED_JUST_NOW.to_owned()
            } else {
                time::stamp(current.created_at, now, offset)
            };
            format!("Current: {when}. This version: {meta}.")
        });
        let lines: Vec<String> = archived
            .then(|| ARCHIVED_NOTE.to_owned())
            .into_iter()
            .chain(current_line)
            .chain(compared(
                &revision.content,
                current.map(|current| &current.content),
                &names,
            ))
            .collect();
        // A version like the current one has nothing to bring back.
        let offered =
            !archived && current.is_none_or(|current| current.content != revision.content);
        let question = Question {
            footer: "Read-only comparison \u{b7} restores the whole template".to_owned(),
            restore: RESTORE_THIS,
            title: format!("Restore the whole template to {at}?"),
            message: message(unheld),
            confirm: RESTORE_CONFIRM.to_owned(),
        };
        let chosen = Chosen {
            revision: id,
            head: head_id,
            undoable: current.is_some(),
            at,
        };
        self.selected = Some((si, ri));
        let stage = flow::confirmation(question, chosen, offered, cx);
        let host = self.surfaces.host.clone();
        let lines = cx.new(|cx| Lines::new("template-change", lines, host, cx));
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

/// What differs, or why nothing is listed.
fn compared(
    version: &MassTemplateContent,
    current: Option<&MassTemplateContent>,
    names: &changes::Names<'_>,
) -> Vec<String> {
    let Some(current) = current else {
        return vec![HEAD_UNREADABLE.to_owned()];
    };
    if version == current {
        return vec![NO_DIFFERENCE.to_owned()];
    }
    changes::differences(version, current, "now", names)
        .into_iter()
        .map(|difference| difference.words)
        .collect()
}

/// What the confirmation says. `unheld` is the template's language when no
/// template holds its fallback role.
fn message(unheld: Option<&str>) -> String {
    let note = unheld.map_or_else(String::new, |language| {
        format!(" It isn\u{2019}t made the {language} fallback; choose that from the list.")
    });
    format!(
        "Mass plans already made from this template don\u{2019}t change. It becomes a new \
         version, so nothing in History is lost.{note}"
    )
}

#[cfg(test)]
mod tests {
    use domain::identity::{EntityId, Timestamp};
    use storage::{MassTemplateContent, StorageError};

    use super::*;

    fn entity(n: u8) -> EntityId {
        EntityId::from_random_bytes([n; 16])
    }

    fn edit(n: u8, content: &MassTemplateContent) -> MassTemplateHistoryEntry {
        let at = Timestamp::from_millis(i64::from(n));
        MassTemplateHistoryEntry {
            id: RevisionId::from_entity(entity(n)),
            created_at: Some(at),
            revision: Ok(MassTemplateRevision {
                content: content.clone(),
                parent: Some(RevisionId::from_entity(entity(n - 1))),
                kind: RevisionKind::Edit,
                session: Some(HistorySessionId::from_entity(entity(100))),
                restored_from: None,
                created_at: at,
            }),
        }
    }

    #[test]
    fn a_damaged_revision_is_one_row_and_the_rest_still_reads() {
        let ids = std::array::from_fn(|at| {
            domain::identity::MassSectionId::from_entity(entity(200 + at as u8))
        });
        let content = MassTemplateContent {
            name: "Misa".to_owned(),
            details: Default::default(),
            sections: domain::mass_sections::default_sections(ids).expect("sections"),
        };
        let damaged = RevisionId::from_entity(entity(3));
        let history = [
            edit(1, &content),
            edit(2, &content),
            MassTemplateHistoryEntry {
                id: damaged,
                created_at: None,
                revision: Err(StorageError::RevisionIntegrity { id: damaged }),
            },
            edit(4, &content),
        ];
        let rows = rows(
            &history,
            ::time::OffsetDateTime::UNIX_EPOCH,
            ::time::UtcOffset::UTC,
        );
        let counts: Vec<usize> = rows.iter().map(|row| row.revisions.len()).collect();
        assert_eq!(counts, [1, 1, 2]);
        assert!(rows[1].revisions[0].unreadable);
        assert_eq!(rows[1].when, "Time unknown");
        assert!(rows[0].revisions[0].current);
        assert_eq!(rows[2].what, "Edited template \u{b7} 2 changes");
    }

    #[test]
    fn a_version_like_the_current_one_says_so_and_an_unreadable_head_says_why() {
        let ids = std::array::from_fn(|at| {
            domain::identity::MassSectionId::from_entity(entity(200 + at as u8))
        });
        let content = MassTemplateContent {
            name: "Misa".to_owned(),
            details: Default::default(),
            sections: domain::mass_sections::default_sections(ids).expect("sections"),
        };
        assert_eq!(
            compared(&content, Some(&content), &|_| None),
            [NO_DIFFERENCE]
        );
        assert_eq!(compared(&content, None, &|_| None), [HEAD_UNREADABLE]);
    }

    #[test]
    fn the_confirmation_says_when_restoring_gives_no_fallback_back() {
        let note = "It isn\u{2019}t made the Cebuano fallback; choose that from the list.";
        assert!(message(Some("Cebuano")).ends_with(note));
        assert!(!message(None).contains("fallback"));
    }
}
