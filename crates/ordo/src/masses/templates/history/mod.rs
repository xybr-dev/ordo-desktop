//! A template's History: its sessions of edits, a read-only list of what
//! differs from the current state, and restoring a version whole (Decisions
//! 6-12 and 140). The list and its rows are those of Songs' History.

mod changes;

use std::{collections::HashSet, rc::Rc};

use domain::{
    identity::{HistorySessionId, MassTemplateId, RevisionId},
    revisions::RevisionKind,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Role, SharedString, Task,
    WeakEntity, Window, div, prelude::*, px, rgb,
};
use storage::{MassTemplateHistoryEntry, MassTemplateRevision};
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, OverlayHost, Toast, TwoStage},
    tokens,
};

use super::{
    TemplateLibrary,
    cards::DAMAGED,
    store::{TemplateWrite, TemplatesStore},
};
use crate::{
    edit_session::NavigationGuard,
    history::{
        BACK, BACK_LABEL, COMPARE_TITLE, COULDNT_SAVE, KEEP, Load, SAVED_JUST_NOW, TITLE,
        UNDO_BLOCKED,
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
/// The toast when the template was edited while a restore was running.
const EDITS_KEPT: &str = "You edited while the restore was running, so your changes were kept. \
                          The restored version is in History.";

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
    host: OverlayHost,
    library: WeakEntity<TemplateLibrary>,
    load: Load,
    revisions: Vec<MassTemplateHistoryEntry>,
    sessions: Vec<SessionRow>,
    expanded: HashSet<usize>,
    active: Item,
    selected: Option<(usize, usize)>,
    focus: FocusHandle,
    reveal: bool,
    history_id: usize,
    compare_id: Option<usize>,
    stage: Option<TwoStage>,
    task: Option<Task<()>>,
    restoring: bool,
    dismissed: bool,
}

/// Opens History on the shell's overlay layer and reads it off the GPUI
/// thread. An answer for a closed slideover is dropped.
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
        host: host.clone(),
        library,
        load: Load::Loading,
        revisions: Vec::new(),
        sessions: Vec::new(),
        expanded: HashSet::new(),
        active: Item::Session(0),
        selected: None,
        focus: cx.focus_handle().tab_stop(true),
        reveal: false,
        history_id: 0,
        compare_id: None,
        stage: None,
        task: None,
        restoring: false,
        dismissed: false,
    });
    let body = view.clone();
    let close = view.clone();
    let name = name.unwrap_or_else(|| DAMAGED.to_owned());
    let overlay = Overlay::slideover(TITLE)
        .description(format!("Mass template \u{b7} {name}"))
        .body(move |environment, window, cx| {
            body.update(cx, |view, cx| {
                view.render_list(FOOTNOTE, environment, window, cx)
            })
        })
        .on_close(move |_, cx| {
            close.update(cx, |view, _| view.dismissed = true);
        });
    let history_id = host.open(overlay, window, cx);
    view.update(cx, |view, _| view.history_id = history_id);
    let read = store.update(cx, |store, cx| store.history(id, cx));
    let weak = view.downgrade();
    let task = window.spawn(cx, async move |cx| {
        let built = match read.await {
            Ok(history) => {
                let now = ::time::OffsetDateTime::now_utc();
                let offset = time::local_offset();
                Ok(cx
                    .background_executor()
                    .spawn(async move {
                        let rows = rows(&history, now, offset);
                        (history, rows)
                    })
                    .await)
            }
            Err(message) => Err(message),
        };
        cx.update(|window, cx| {
            let _ = weak.update(cx, |view, cx| {
                if view.dismissed {
                    return;
                }
                match built {
                    Ok((history, rows)) => {
                        view.revisions = history;
                        view.sessions = rows;
                        view.expanded = HashSet::from([0]);
                        view.load = Load::Ready;
                    }
                    Err(message) => view.load = Load::Failed(message),
                }
                // Only the drawn list has a key handler for Escape to use.
                if matches!(view.load, Load::Ready) && view.host.depth(cx) == 1 {
                    view.focus.focus(window, cx);
                }
                cx.notify();
            });
        })
        .ok();
    });
    view.update(cx, |view, _| view.task = Some(task));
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

    fn event(&self, at: usize) -> (String, &'static str, String) {
        let Some(revision) = self.readable(at) else {
            return (
                "A version that can\u{2019}t be read".to_owned(),
                "Damaged",
                "This version can\u{2019}t be read".to_owned(),
            );
        };
        match revision.kind {
            RevisionKind::Creation => (
                "Created template".to_owned(),
                "Creation",
                format!("Created {}", revision.content.name),
            ),
            RevisionKind::Restoration => {
                let from = self
                    .by_id(revision.restored_from)
                    .map(|from| time::when(from.created_at, self.now, self.offset));
                (
                    "Restored a version".to_owned(),
                    "Restore",
                    from.map_or_else(
                        || "Restored an earlier version".to_owned(),
                        |when| format!("Restored the version from {when}"),
                    ),
                )
            }
            _ => {
                let line = self.line(at);
                (line.clone(), "Manual edit", line)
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
            load: &self.load,
            sessions: &self.sessions,
            expanded: &mut self.expanded,
            active: &mut self.active,
            reveal: &mut self.reveal,
            selected: self.selected,
            focus: &self.focus,
            host: &self.host,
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
        let current_line = current.map(|current| {
            let recent = now.unix_timestamp() * 1_000 - current.created_at.millis() < 60_000;
            let when = if recent {
                SAVED_JUST_NOW.to_owned()
            } else {
                time::stamp(current.created_at, now, offset)
            };
            format!("Current: {when}. This version: {meta}.")
        });
        let lines: Vec<String> = match current {
            None => vec![HEAD_UNREADABLE.to_owned()],
            Some(current) => {
                let found = changes::differences(&revision.content, &current.content, "now");
                if found.is_empty() {
                    vec![NO_DIFFERENCE.to_owned()]
                } else {
                    found
                        .into_iter()
                        .map(|difference| difference.words)
                        .collect()
                }
            }
        };
        let undoable = current.is_some();
        let (archived, note) = {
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
            // Restoring never gives the role back, which matters when the
            // language has no holder of it.
            let note = record.and_then(|record| {
                let language = record.template.language();
                let held = store
                    .templates()
                    .templates()
                    .any(|t| t.is_fallback() && t.language() == language);
                (!held).then(|| {
                    format!(
                        " It isn\u{2019}t made the {language} fallback; choose that from the \
                         list."
                    )
                })
            });
            (archived, note.unwrap_or_default())
        };
        let lines: Rc<[String]> = archived
            .then(|| ARCHIVED_NOTE.to_owned())
            .into_iter()
            .chain(current_line)
            .chain(lines)
            .collect();
        self.selected = Some((si, ri));
        let weak = cx.weak_entity();
        let confirmed_at = at.clone();
        let mut stage = TwoStage::new(
            "Read-only comparison \u{b7} restores the whole template",
            BACK,
            RESTORE_THIS,
            cx,
        )
        .confirmation(
            format!("Restore the whole template to {at}?"),
            format!(
                "Mass plans already made from this template don\u{2019}t change. It becomes a \
                 new version, so nothing in History is lost.{note}"
            ),
            KEEP,
            RESTORE_CONFIRM,
            move |window, cx| {
                let at = confirmed_at.clone();
                let _ = weak.update(cx, |view, cx| {
                    let Some(stage) = view.stage.clone() else {
                        return;
                    };
                    let restore = Restore {
                        revision: id,
                        head: head_id,
                        at,
                        undoable,
                    };
                    view.restore(restore, stage, window, cx);
                });
            },
        );
        if archived {
            stage = stage.without_ask();
        }
        self.stage = Some(stage.clone());
        let closed = cx.weak_entity();
        let overlay = Overlay::slideover(COMPARE_TITLE)
            .back(BACK_LABEL)
            .description(meta)
            .body(move |environment, _, _| differences(&lines, environment))
            .on_close(move |_, cx| {
                let _ = closed.update(cx, |view, cx| {
                    view.stage = None;
                    view.compare_id = None;
                    cx.notify();
                });
            })
            .two_stage(stage);
        self.compare_id = Some(self.host.open(overlay, window, cx));
        cx.notify();
    }

    /// Restores a version. On success both surfaces close and the toast offers
    /// Undo; a refusal stays in the footer and writes nothing.
    fn restore(
        &mut self,
        restore: Restore,
        stage: TwoStage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.restoring {
            return;
        }
        self.restoring = true;
        let id = self.id;
        let mark = self
            .library
            .update(cx, |library, cx| library.editor_mark(id, cx))
            .ok()
            .flatten();
        let write = TemplateWrite::Restore {
            id,
            revision: restore.revision,
            expected: restore.head,
        };
        let task = self.store.update(cx, |store, cx| store.write(write, cx));
        let weak = cx.weak_entity();
        // Held here: History can be closed before the write is answered.
        let surfaces: Vec<usize> = self
            .compare_id
            .into_iter()
            .chain([self.history_id])
            .collect();
        let (host, store, library) = (self.host.clone(), self.store.clone(), self.library.clone());
        // Detached: the store commits the write either way.
        window
            .spawn(cx, async move |cx| {
                let outcome = task.await;
                cx.update(|window, cx| {
                    let view = weak.upgrade();
                    if let Some(view) = &view {
                        view.update(cx, |view, _| view.restoring = false);
                    }
                    match outcome {
                        // Closing runs the surfaces' hooks, which update the
                        // view, so this is outside any update of it.
                        Ok(written) => {
                            for surface in surfaces {
                                host.close(surface, window, cx);
                            }
                            let shown = library
                                .update(cx, |library, cx| library.restored(id, mark, window, cx))
                                .unwrap_or(true);
                            if !shown {
                                host.notify(Toast::failure(EDITS_KEPT), cx);
                                return;
                            }
                            let toast = Toast::confirmation(format!(
                                "Restored the version from {}. Every earlier version is still \
                                 in History.",
                                restore.at
                            ));
                            let toast = match written.revision.filter(|_| restore.undoable) {
                                Some(new_head) => {
                                    let undo = Undo {
                                        id,
                                        previous: restore.head,
                                        new_head,
                                        store,
                                        host: host.clone(),
                                        library,
                                    };
                                    toast.undo("Undo", move |window, cx| {
                                        undo.clone().run(window, cx);
                                    })
                                }
                                None => toast,
                            };
                            host.notify(toast, cx);
                        }
                        Err(message) => {
                            let message = if message.is_empty() {
                                SharedString::from(COULDNT_SAVE)
                            } else {
                                message
                            };
                            if view.is_some_and(|view| !view.read(cx).dismissed) {
                                stage.set_refusal(Some(message), cx);
                            } else {
                                host.notify(Toast::failure(message), cx);
                            }
                        }
                    }
                })
                .ok();
            })
            .detach();
    }
}

/// The version a confirmation restores, and the head it restores over.
struct Restore {
    revision: RevisionId,
    head: RevisionId,
    at: String,
    /// Whether the head can be read, so that Undo can bring it back.
    undoable: bool,
}

/// The toast's **Undo**: the previous head restored over the new one.
#[derive(Clone)]
struct Undo {
    id: MassTemplateId,
    previous: RevisionId,
    new_head: RevisionId,
    store: Entity<TemplatesStore>,
    host: OverlayHost,
    library: WeakEntity<TemplateLibrary>,
}

impl Undo {
    /// Writes what an open editor has pending first, so that Undo never
    /// overwrites it.
    fn run(self, window: &mut Window, cx: &mut App) {
        let flush = self
            .library
            .update(cx, |library, cx| library.flush_editor(self.id, cx))
            .unwrap_or_else(|_| Task::ready(NavigationGuard::Proceed));
        // Detached: a write that began must not be cancelled.
        window
            .spawn(cx, async move |cx| {
                if flush.await == NavigationGuard::Blocked {
                    cx.update(|_, cx| self.host.notify(Toast::failure(UNDO_BLOCKED), cx))
                        .ok();
                    return;
                }
                let sent = cx.update(|_, cx| {
                    let mark = self
                        .library
                        .update(cx, |library, cx| library.editor_mark(self.id, cx))
                        .ok()
                        .flatten();
                    let write = TemplateWrite::Restore {
                        id: self.id,
                        revision: self.previous,
                        expected: self.new_head,
                    };
                    let task = self.store.update(cx, |store, cx| store.write(write, cx));
                    (mark, task)
                });
                let Ok((mark, task)) = sent else { return };
                let outcome = task.await;
                cx.update(|window, cx| match outcome {
                    Ok(_) => {
                        let shown = self
                            .library
                            .update(cx, |library, cx| {
                                library.restored(self.id, mark, window, cx)
                            })
                            .unwrap_or(true);
                        if !shown {
                            self.host.notify(Toast::failure(EDITS_KEPT), cx);
                        }
                    }
                    Err(message) => self.host.notify(Toast::failure(message), cx),
                })
                .ok();
            })
            .detach();
    }
}

/// The comparison: each difference a line of its own.
fn differences(lines: &[String], environment: UiEnvironment) -> AnyElement {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    let rows = lines.iter().enumerate().map(|(at, line)| {
        div()
            .id(("template-change", at))
            .debug_selector(move || format!("template-change-{at}"))
            .role(Role::ListItem)
            .aria_label(line.clone())
            .p(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .child(line.clone())
    });
    div()
        .id("template-changes")
        .role(Role::List)
        .aria_label("What differs")
        .flex()
        .flex_col()
        .children(rows)
        .into_any_element()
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
}
