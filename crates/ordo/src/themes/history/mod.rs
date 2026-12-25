//! A Theme's History: every saved version, a read-only comparison of one with
//! the current Theme on real slides, and restoring a version whole (Decisions
//! 6-12 and 104). The list and the restore are those of Songs' History.
//!
//! Looking changes nothing. Only **Restore** asks about unsaved changes in the
//! editor, as leaving it does.

use std::{cell::RefCell, collections::HashSet, rc::Rc};

use domain::{
    identity::{RevisionId, ThemeId},
    revisions::RevisionKind,
    themes::{ThemeDifference, ThemeSettings, summarize_theme_changes, theme_differences},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, ParentElement, SharedString, Styled, Task, WeakEntity, Window, div, px, rgb,
};
use storage::{ThemeHistoryEntry, ThemeRecord, ThemeRevision};
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, OverlayHost, TwoStage},
    tokens,
};

use super::{
    editor::{
        ThemeEditor,
        preview::{Slide, draw_saved},
        specimens::SAMPLES,
    },
    library::{
        ThemeLibrary,
        store::{ARCHIVED, BUSY, PlanCounts, STALE, ThemeLibrarySource, ThemeWrite, ThemesStore},
        unsaved_question,
    },
};
use crate::{
    canonical_views::live_viewport,
    history::{
        AfterRestore, BACK_LABEL, COULDNT_SAVE, Load, SAVED_JUST_NOW,
        flow::{self, Chosen, Question, RestorableHistory, Restorer, Surfaces, Write},
        lines::Lines,
        list::{HistoryList, Item, ListParts},
        model::{Group, SessionRow, Words, rows_of},
        time,
    },
    plate_images,
};

/// The line under the list.
const FOOTNOTE: &str =
    "Every saved change is kept. Select a version to compare it with the current Theme.";
/// The title of the comparison.
const COMPARE_TITLE: &str = "Compare version";
/// The footer's first-stage action.
const RESTORE_THIS: &str = "Restore this version";
const NO_DIFFERENCE: &str = "This version is the same as the current Theme.";
const HEAD_UNREADABLE: &str = "The current version can\u{2019}t be read, so there is nothing to \
                               compare with. Restoring brings back this version.";
const STALE_HERE: &str = "This Theme changed in the meantime. Close History and open it again.";
const UNDO_STALE: &str = "Nothing was undone: the Theme changed after the restore.";
/// The question before unsaved changes are replaced. Its own title, so that a
/// way out of the editor still asks its own question over it.
const SAVE_BEFORE: &str = "Save changes before restoring?";
const PLANS_CHANGED: &str = "The Mass plans that use this Theme changed. Close this comparison \
                             and open the version again.";
const PLANS_UNREAD: &str = "The Mass plans that use this Theme couldn\u{2019}t be read. Try again.";
const SAVED_ALREADY: &str = "What you saved is the same as this version, so there is nothing \
                             left to restore.";
const SLIDE_UNDRAWN: &str = "This slide can\u{2019}t be drawn.";
const PICTURE_MISSING: &str =
    "The background picture is missing or damaged, so the fallback color is shown.";
const PICTURE_UNREAD: &str =
    "The background picture couldn\u{2019}t be read, so the fallback color is shown.";
/// The width of each of the two slides, which fit side by side on a wide
/// slideover and go under each other on a narrow one.
const SLIDE_WIDTH: f32 = 320.0;

/// What History is opened on.
pub(super) struct Request {
    pub(super) id: ThemeId,
    pub(super) name: String,
    /// The editor's sample the slides are drawn with.
    pub(super) sample: usize,
    pub(super) store: Entity<ThemesStore>,
    pub(super) host: OverlayHost,
    pub(super) library: WeakEntity<ThemeLibrary>,
}

/// The History slideover of one Theme.
struct ThemeHistory {
    id: ThemeId,
    sample: usize,
    store: Entity<ThemesStore>,
    library: WeakEntity<ThemeLibrary>,
    surfaces: Surfaces,
    load: Load,
    revisions: Vec<ThemeHistoryEntry>,
    /// How many Mass plans use the Theme now.
    plans: usize,
    sessions: Vec<SessionRow>,
    expanded: HashSet<usize>,
    active: Item,
    selected: Option<(usize, usize)>,
    focus: FocusHandle,
    reveal: bool,
    stage: Option<TwoStage>,
    /// The open comparison; dropping it releases its pictures.
    comparison: Option<Entity<Comparison>>,
    /// The restore confirmed and not sent yet. Keep, Escape and closing the
    /// comparison forget it, so that a late answer restores nothing.
    pending: Option<Chosen>,
    /// The count asked for when the restore was confirmed.
    counting: Option<Task<()>>,
    /// The changes to drop from the editor once the restore stood.
    discarding: Option<(Entity<ThemeEditor>, ThemeSettings)>,
}

/// Opens History on the shell's overlay layer and reads it off the GPUI
/// thread.
pub(super) fn open(request: Request, window: &mut Window, cx: &mut App) {
    let Request {
        id,
        name,
        sample,
        store,
        host,
        library,
    } = request;
    let view = cx.new(|cx| ThemeHistory {
        id,
        sample,
        store: store.clone(),
        library,
        surfaces: Surfaces::new(host),
        load: Load::Loading,
        revisions: Vec::new(),
        plans: 0,
        sessions: Vec::new(),
        expanded: HashSet::new(),
        active: Item::Session(0),
        selected: None,
        focus: cx.focus_handle().tab_stop(true),
        reveal: false,
        stage: None,
        comparison: None,
        pending: None,
        counting: None,
        discarding: None,
    });
    flow::open(&view, format!("Theme \u{b7} {name}"), FOOTNOTE, window, cx);
    let read = store.update(cx, |store, cx| store.history(id, cx));
    flow::load(
        &view,
        read,
        |read, now, offset| rows(&read.0, now, offset),
        window,
        cx,
    );
}

/// The words for a Theme's revisions.
struct Revisions<'a> {
    history: &'a [ThemeHistoryEntry],
    now: ::time::OffsetDateTime,
    offset: ::time::UtcOffset,
}

impl Revisions<'_> {
    fn readable(&self, at: usize) -> Option<&ThemeRevision> {
        self.history.get(at)?.revision.as_ref().ok()
    }

    fn by_id(&self, id: Option<RevisionId>) -> Option<&ThemeRevision> {
        let entry = self.history.iter().find(|entry| Some(entry.id) == id)?;
        entry.revision.as_ref().ok()
    }
}

/// What differs between two saved states.
fn differences(version: &ThemeRevision, current: &ThemeRevision) -> Vec<ThemeDifference> {
    let (version, current) = (&version.theme, &current.theme);
    theme_differences(
        (version.name(), version.settings()),
        (current.name(), current.settings()),
    )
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

    /// Theme saves are not grouped into sessions.
    fn session(&self, ats: &[usize]) -> (&'static str, Vec<String>) {
        ("Theme", ats.iter().map(|&at| self.event(at).2).collect())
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
                "Created Theme".to_owned(),
                "Creation".to_owned(),
                format!("Created {}", revision.theme.name()),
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
                let line = self.by_id(revision.parent).map_or_else(
                    || "Saved".to_owned(),
                    |before| summarize_theme_changes(&differences(before, revision)),
                );
                (line.clone(), "Save".to_owned(), line)
            }
        }
    }
}

/// The rows of `history`, oldest first as storage returns it, newest first.
fn rows(
    history: &[ThemeHistoryEntry],
    now: ::time::OffsetDateTime,
    offset: ::time::UtcOffset,
) -> Vec<SessionRow> {
    let words = Revisions {
        history,
        now,
        offset,
    };
    let groups = (0..history.len()).map(Group::Event).collect();
    rows_of(groups, history.len(), &words, now, offset)
}

impl HistoryList for ThemeHistory {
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

impl RestorableHistory for ThemeHistory {
    type Of = ();
    type Read = (Vec<ThemeHistoryEntry>, usize);

    fn surfaces(&mut self) -> &mut Surfaces {
        &mut self.surfaces
    }

    fn stage(&mut self) -> &mut Option<TwoStage> {
        &mut self.stage
    }

    fn restorer(&self) -> Restorer<()> {
        let (id, store) = (self.id, self.store.clone());
        let write: Write = Rc::new(move |revision, expected, undoing, cx| {
            let write = ThemeWrite::Restore(revision, expected);
            let task = store.update(cx, |store, cx| store.write(write, cx));
            let store = store.clone();
            cx.spawn(async move |cx| match task.await {
                Ok(_) => {
                    let head = cx.update(|cx| {
                        let record = store.read(cx).record(id);
                        record.map(|record| record.theme.revision())
                    });
                    head.ok_or_else(|| COULDNT_SAVE.into())
                }
                Err(message) => Err(refusal(message, undoing)),
            })
        });
        let dropped = RefCell::new(self.discarding.clone());
        let host = self.surfaces.host.clone();
        // The editor and the cards follow the store by themselves.
        let after = AfterRestore::new(move |(), _, cx| {
            if let Some((editor, staged)) = dropped.borrow_mut().take() {
                editor.update(cx, |editor, cx| editor.discard(&staged, cx));
            }
        })
        // A save's Undo is dead once the restore moves past it.
        .submitting(move |cx| host.dismiss_confirmations(cx));
        Restorer {
            of: (),
            write,
            after,
        }
    }

    fn loaded(&mut self, read: Result<(Self::Read, Vec<SessionRow>), SharedString>) {
        match read {
            Ok(((history, plans), rows)) => {
                self.revisions = history;
                self.plans = plans;
                self.sessions = rows;
                self.expanded = HashSet::from([0]);
                self.load = Load::Ready;
            }
            Err(message) => self.load = Load::Failed(message),
        }
    }

    fn comparison_closed(&mut self) {
        self.comparison = None;
        self.forget_restore();
    }
}

/// A refused restore, said for this surface.
fn refusal(message: SharedString, undoing: bool) -> SharedString {
    if message == STALE {
        if undoing { UNDO_STALE } else { STALE_HERE }.into()
    } else if message == ARCHIVED {
        "This Theme is archived. Restore it in Themes first.".into()
    } else {
        message
    }
}

impl ThemeHistory {
    fn forget_restore(&mut self) {
        self.pending = None;
        self.counting = None;
    }

    /// Opens the nested comparison of one version with the current Theme.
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
        let store = self.store.read(cx);
        let name = store.record(self.id).map_or_else(
            || version.theme.name().to_owned(),
            |record| record.theme.name().to_owned(),
        );
        let source = store.source();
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
            Some(current) => {
                let found = differences(version, current);
                if found.is_empty() {
                    vec![NO_DIFFERENCE.to_owned()]
                } else {
                    let said = found.into_iter().map(|difference| difference.words);
                    said.collect()
                }
            }
        };
        let lines: Vec<String> = when.into_iter().chain(compared).collect();
        // A version like the current one has nothing to bring back.
        let offered = current.is_none_or(|current| {
            current.theme.name() != version.theme.name()
                || current.theme.settings() != version.theme.settings()
        });
        let question = self.question(&name, &at);
        let chosen = Chosen {
            revision: id,
            head: head_id,
            undoable: current.is_some(),
            at,
        };
        let (version, current) = (version.clone(), current.cloned());
        self.selected = Some((si, ri));
        let weak = cx.weak_entity();
        let stage = flow::confirmation(question, chosen, offered, Self::confirmed, cx).on_keep(
            move |_, cx| {
                let _ = weak.update(cx, |view, _| view.forget_restore());
            },
        );
        let host = self.surfaces.host.clone();
        let sample = self.sample;
        let comparison = cx.new(|cx| {
            let lines = cx.new(|cx| Lines::new("theme-change", lines, host, cx));
            Comparison::new(source, sample, version, current, lines, cx)
        });
        let focus = comparison.read(cx).lines.read(cx).focus_handle();
        self.comparison = Some(comparison.clone());
        let overlay = Overlay::slideover(COMPARE_TITLE)
            .wide()
            .back(BACK_LABEL)
            .description(meta)
            .body(move |environment, window, cx| {
                comparison.update(cx, |comparison, cx| {
                    comparison.render(environment, window, cx)
                })
            });
        flow::show_comparison(self, overlay, stage, window, cx);
        focus.focus(window, cx);
    }

    /// The question of a shared **Save** when several Mass plans use the Theme,
    /// else the plain one.
    fn question(&self, name: &str, at: &str) -> Question {
        let footer = "Read-only comparison \u{b7} restores the whole Theme".to_owned();
        let plans = self.plans;
        let (title, message, confirm) = if plans > 1 {
            (
                format!("Save {name} for {plans} Mass plans?"),
                format!(
                    "Every Mass plan that uses {name} will show the restored version. \
                     Presentations already made don\u{2019}t change, and Undo stays available."
                ),
                format!("Save for {plans} plans"),
            )
        } else {
            (
                format!("Restore the whole Theme to {at}?"),
                "Presentations already made don\u{2019}t change. It becomes a new version, so \
                 nothing in History is lost."
                    .to_owned(),
                "Restore entire Theme".to_owned(),
            )
        };
        Question {
            footer,
            restore: RESTORE_THIS,
            title,
            message,
            confirm,
        }
    }

    /// Counts the Mass plans again: the question was worded when History
    /// opened.
    fn confirmed(&mut self, chosen: Chosen, window: &mut Window, cx: &mut Context<Self>) {
        self.pending = Some(chosen);
        let counted = self.store.read(cx).source().mass_plan_counts();
        self.counting = Some(cx.spawn_in(window, async move |this, cx| {
            let counted = counted.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.counted(counted.map_err(|error| error.to_string()), window, cx);
            });
        }));
    }

    /// Restores, unless the question asked was wrong or the editor holds
    /// changes that would be in the way.
    fn counted(
        &mut self,
        counted: Result<PlanCounts, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (true, Some(stage)) = (self.pending.is_some(), self.stage.clone()) else {
            return;
        };
        let plans = match counted {
            Ok(counts) => counts.get(&self.id).copied().unwrap_or(0),
            Err(error) => {
                eprintln!("the Mass plans using a Theme were not read: {error}");
                stage.set_refusal(Some(PLANS_UNREAD.into()), cx);
                return;
            }
        };
        // The question names the number only when more than one plan uses it.
        if plans != self.plans && plans.max(self.plans) > 1 {
            self.plans = plans;
            stage.set_refusal(Some(PLANS_CHANGED.into()), cx);
            return;
        }
        let library = self.library.upgrade();
        let editor = library.and_then(|library| library.read(cx).editor_of(self.id, cx));
        match editor {
            Some(editor) if editor.read(cx).save_under_way() => {
                stage.set_refusal(Some(BUSY.into()), cx);
            }
            Some(editor) if editor.read(cx).is_dirty() => {
                self.ask_about_changes(editor, window, cx);
            }
            _ => self.resume(false, window, cx),
        }
    }

    /// Sends the restore that was confirmed, if its comparison is still open.
    /// After a save it is made over the version just saved.
    fn resume(&mut self, saved: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(mut chosen), Some(stage)) = (self.pending.take(), self.stage.clone()) else {
            return;
        };
        if saved && let Some(record) = self.store.read(cx).record(self.id) {
            let head = record.theme.revision();
            let same = self
                .revisions
                .iter()
                .filter(|entry| entry.id == chosen.revision)
                .filter_map(|entry| entry.revision.as_ref().ok())
                .any(|version| {
                    version.theme.name() == record.theme.name()
                        && version.theme.settings() == record.theme.settings()
                });
            if same {
                stage.set_refusal(Some(SAVED_ALREADY.into()), cx);
                return;
            }
            chosen.head = head;
        }
        flow::restore(self, chosen, stage, window, cx);
    }

    /// The question of leaving the editor with unsaved changes (Decision 101),
    /// asked before they would be replaced.
    fn ask_about_changes(
        &mut self,
        editor: Entity<ThemeEditor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.weak_entity();
        let host = self.surfaces.host.clone();
        let conflicted = editor.read(cx).is_conflicted();
        let discard = {
            let (weak, host, editor) = (weak.clone(), host.clone(), editor.clone());
            move |window: &mut Window, cx: &mut App| {
                host.close_top(window, cx);
                let dropped = editor.read(cx).settings_staged().clone();
                let _ = weak.update(cx, |view, cx| {
                    view.discarding = Some((editor.clone(), dropped));
                    view.resume(false, window, cx);
                    view.discarding = None;
                });
            }
        };
        let save = move |window: &mut Window, cx: &mut App| {
            let weak = weak.clone();
            let then = Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |view, cx| view.resume(true, window, cx));
            });
            editor.update(cx, |editor, cx| editor.save_then(then, window, cx));
        };
        let title = SAVE_BEFORE.to_owned();
        let dialog = unsaved_question(title, "Restoring", conflicted, save, discard);
        host.open(dialog, window, cx);
    }
}

/// A version's slide beside the current one, over the differences in words.
struct Comparison {
    version: Option<Slide>,
    current: Option<Slide>,
    /// False when the current version can't be read.
    compared: bool,
    sample: usize,
    lines: Entity<Lines>,
    /// Draws one slide and then the other.
    _drawing: Task<()>,
}

/// `revision` as a record a slide can be drawn from.
fn record(revision: ThemeRevision) -> ThemeRecord {
    ThemeRecord {
        theme: revision.theme,
        background: None,
        created_at: revision.created_at,
        archived_at: None,
        is_parish_default: false,
    }
}

impl Comparison {
    fn new(
        source: Rc<dyn ThemeLibrarySource>,
        sample: usize,
        version: ThemeRevision,
        current: Option<ThemeRevision>,
        lines: Entity<Lines>,
        cx: &mut Context<Self>,
    ) -> Self {
        let compared = current.is_some();
        let content = || SAMPLES.get(sample).map(|sample| sample.content());
        let version = content().map(|content| (record(version), content));
        let current = current
            .zip(content())
            .map(|(current, content)| (record(current), content));
        let drawing = cx.spawn(async move |this, cx| {
            let mut decoded = None;
            if let Some((record, content)) = version {
                let slide = draw_saved(source.as_ref(), record, content, &mut decoded, cx).await;
                let _ = this.update(cx, |this, cx| {
                    this.version = Some(slide);
                    cx.notify();
                });
            }
            if let Some((record, content)) = current {
                let slide = draw_saved(source.as_ref(), record, content, &mut decoded, cx).await;
                let _ = this.update(cx, |this, cx| {
                    this.current = Some(slide);
                    cx.notify();
                });
            }
        });
        // The pictures go once nothing shows them.
        cx.on_release(|_, cx| cx.defer(plate_images::release_dead))
            .detach();
        Self {
            version: None,
            current: None,
            compared,
            sample,
            lines,
            _drawing: drawing,
        }
    }

    /// One side; `slide` is `None` while it is being drawn.
    fn column(
        &self,
        slide: Option<&Slide>,
        (selector, title): (&'static str, &'static str),
        environment: UiEnvironment,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let picture = SAMPLES.get(self.sample).and_then(|sample| sample.picture());
        let shown = match slide.and_then(|slide| slide.frame.clone()) {
            Some(frame) => live_viewport(Some(frame), picture, SLIDE_WIDTH, None, environment),
            None => div()
                .w(px(SLIDE_WIDTH))
                .h(px(SLIDE_WIDTH * 9.0 / 16.0))
                .bg(rgb(palette.surface_secondary))
                .into_any_element(),
        };
        let note = slide.and_then(|slide| {
            if slide.frame.is_none() {
                Some(SLIDE_UNDRAWN)
            } else if slide.unread {
                Some(PICTURE_UNREAD)
            } else {
                slide.degraded.then_some(PICTURE_MISSING)
            }
        });
        let note = note.map(|note| {
            div()
                .debug_selector(move || format!("{selector}-fallback"))
                .w(px(SLIDE_WIDTH))
                .text_size(px(scale.apply(tokens::typography::META.size)))
                .text_color(rgb(palette.warning))
                .child(note)
        });
        div()
            .debug_selector(move || selector.into())
            .flex()
            .flex_col()
            .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(shown)
            .children(note)
            .into_any_element()
    }

    fn render(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scale = environment.preferences().scale;
        let space = px(scale.apply(tokens::spacing::RELATED));
        let version = self.column(
            self.version.as_ref(),
            ("theme-history-version", "This version"),
            environment,
        );
        let current = self.compared.then(|| {
            let copy = ("theme-history-current", "Current");
            self.column(self.current.as_ref(), copy, environment)
        });
        let lines = self
            .lines
            .update(cx, |lines, cx| lines.render(environment, window, cx));
        div()
            .flex()
            .flex_col()
            .gap(space)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(space)
                    .child(version)
                    .children(current),
            )
            .child(lines)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use domain::{
        identity::{EntityId, Timestamp},
        themes::{GroupChange, TextGroup, Theme, ordo_black},
    };
    use storage::StorageError;

    use super::*;

    fn id(n: u8) -> EntityId {
        EntityId::from_random_bytes([n; 16])
    }

    fn entry(n: u8, kind: RevisionKind, weight: u16) -> ThemeHistoryEntry {
        let at = Timestamp::from_millis(i64::from(n));
        let settings = ordo_black()
            .settings()
            .with_group(TextGroup::Lyrics, GroupChange::Weight(weight))
            .expect("weight");
        let revision = RevisionId::from_entity(id(n));
        let theme =
            Theme::new(ThemeId::from_entity(id(100)), "Misa", settings, revision).expect("theme");
        ThemeHistoryEntry {
            id: revision,
            created_at: Some(at),
            revision: Ok(ThemeRevision {
                theme,
                parent: (n > 1).then(|| RevisionId::from_entity(id(n - 1))),
                kind,
                restored_from: None,
                created_at: at,
            }),
        }
    }

    #[test]
    fn each_save_is_one_row_that_says_what_changed() {
        let damaged = RevisionId::from_entity(id(3));
        let history = [
            entry(1, RevisionKind::Creation, 800),
            entry(2, RevisionKind::Edit, 400),
            ThemeHistoryEntry {
                id: damaged,
                created_at: None,
                revision: Err(StorageError::RevisionIntegrity { id: damaged }),
            },
            entry(4, RevisionKind::Edit, 700),
        ];
        let rows = rows(
            &history,
            ::time::OffsetDateTime::UNIX_EPOCH,
            ::time::UtcOffset::UTC,
        );
        let what: Vec<&str> = rows.iter().map(|row| row.what.as_str()).collect();
        assert_eq!(
            what,
            [
                "Saved",
                "A version that can\u{2019}t be read",
                "Changed Lyrics",
                "Created Theme"
            ]
        );
        assert!(rows[0].revisions[0].current);
        assert!(rows[1].revisions[0].unreadable);
    }

    #[test]
    fn a_refusal_that_cannot_be_tried_again_says_what_to_do() {
        assert_eq!(refusal(STALE.into(), false), STALE_HERE);
        assert_eq!(refusal(STALE.into(), true), UNDO_STALE);
        assert_eq!(refusal(BUSY.into(), false), BUSY);
    }
}
