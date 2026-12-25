//! Behaviour of Masses → Templates through the shell that hosts it, over a
//! real parish store, with a test double for damage and storage failures.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use domain::{
    identity::{
        HistorySessionId, MassItemId, MassSectionId, MassTemplateId, RevisionId, Timestamp,
    },
    mass_planning::{
        HydrateReserved, LiturgicalDay, MassTemplate, MassTemplateDraft, MassTemplates,
        Requirement, Season, TemplateDetails, TemplateItem, TemplateItemKind,
    },
    mass_sections::{MassSections, default_sections},
};
use gpui::{AppContext as _, Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use storage::{
    DamagedMassTemplate, MassTemplateContent, MassTemplateHistoryEntry, MassTemplateList,
    MassTemplateRecord, StorageError,
};

use super::{
    Row, RowAction, TemplateLibrary,
    cards::DAMAGED,
    store::{LinkNames, TemplateSource, TemplatesState},
};
use crate::{
    BUILD_IDENTITY,
    shell::{ShellView, rail::Destination},
    songs::{
        LibraryStore, StorageSlot,
        choirs::tests::{click, open_parish, present, temp_dir, wait},
        lyrics::tests::{dialog, entity, toasts},
        store::fresh_entity,
    },
    themes::runtime::StoreFuture,
};

pub(super) fn settle(cx: &mut VisualTestContext) {
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

pub(super) fn press(cx: &mut VisualTestContext, keys: &str) {
    for key in keys.split_whitespace() {
        let keystroke = gpui::Keystroke::parse(key).expect("key");
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        cx.run_until_parked();
    }
}

/// The shell on Masses → Templates.
fn open_shell(
    cx: &mut TestAppContext,
    store: Entity<LibraryStore>,
) -> (Entity<ShellView>, &mut VisualTestContext) {
    cx.update(crate::init_ui).expect("ui");
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = ShellView::new(BUILD_IDENTITY, window, cx);
        shell.set_library_store(store, window, cx);
        shell.open(Destination::Masses, window, cx);
        window.activate_window();
        let focus = shell.focus_handle(cx);
        window.focus(&focus, cx);
        shell
    });
    cx.simulate_resize(size(px(1920.0), px(1080.0)));
    settle(cx);
    let tab = cx.debug_bounds("tab-3");
    click(cx, "tab-3");
    let chosen = shell.read_with(cx, |shell, cx| shell.local_view(cx));
    settle(cx);
    // This click is lost now and then on a busy machine. Say what was seen.
    let shown = shell.read_with(cx, |shell, cx| shell.local_view(cx));
    assert_eq!(
        (chosen, shown),
        (Some("Templates"), Some("Templates")),
        "the tab was at {tab:?} and is at {:?}, {} surfaces open, templates {:?}",
        cx.debug_bounds("tab-3"),
        shell.read_with(cx, |shell, cx| shell.overlays().depth(cx)),
        shell.read_with(cx, |shell, cx| shell
            .templates()
            .read(cx)
            .store()
            .read(cx)
            .state()
            .clone()),
    );
    (shell, cx)
}

/// A fixed, empty structure with one Song slot, one Reading slot and a Hold.
pub(super) fn structure() -> MassSections<TemplateItem> {
    let ids = std::array::from_fn(|_| MassSectionId::from_entity(fresh_entity()));
    let mut sections = default_sections::<TemplateItem>(ids).expect("sections");
    let kinds = [
        (
            "Entrance Song",
            Requirement::Required,
            TemplateItemKind::SongSlot {
                moment: "Entrance".to_owned(),
            },
        ),
        (
            "Gospel",
            Requirement::Optional,
            TemplateItemKind::ReadingSlot {
                role: domain::mass_planning::ReadingRole::Gospel,
                exchanges: Default::default(),
            },
        ),
        ("Silence", Requirement::Always, TemplateItemKind::Hold),
    ];
    let section = ids[0];
    for (title, requirement, kind) in kinds {
        let id = MassItemId::from_entity(fresh_entity());
        let item = TemplateItem::new(id, title, requirement, kind).expect("item");
        let end = sections.section(section).expect("section").items().len();
        sections.add_item(section, end, item).expect("added");
    }
    sections
}

pub(super) fn draft(name: &str, language: &str) -> MassTemplateDraft {
    MassTemplateDraft::new(name, language, structure())
}

/// Stores a template behind the list's back.
pub(super) fn seed(
    cx: &mut TestAppContext,
    slot: &StorageSlot,
    draft: MassTemplateDraft,
) -> MassTemplateId {
    let made = slot
        .with(|storage| storage.create_mass_template(draft))
        .expect("open");
    let record = cx.foreground_executor().block_test(made).expect("created");
    record.template.id()
}

/// The page over a fresh, real parish store holding what `drafts` describe.
pub(super) fn parish<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
    drafts: Vec<MassTemplateDraft>,
) -> (
    PathBuf,
    StorageSlot,
    Entity<ShellView>,
    &'a mut VisualTestContext,
) {
    cx.executor().allow_parking();
    let dir = temp_dir(tag);
    let (slot, store) = open_parish(cx, &dir);
    for draft in drafts {
        seed(cx, &slot, draft);
    }
    let (shell, vcx) = open_shell(cx, store);
    wait_ready(&shell, vcx);
    (dir, slot, shell, vcx)
}

pub(super) fn close(cx: &mut VisualTestContext, slot: &StorageSlot, dir: &Path) {
    cx.foreground_executor().block_test(slot.shutdown());
    let _ = std::fs::remove_dir_all(dir);
}

pub(super) fn library(
    shell: &Entity<ShellView>,
    cx: &mut VisualTestContext,
) -> Entity<TemplateLibrary> {
    shell.read_with(cx, |shell, _| shell.templates().clone())
}

pub(super) fn wait_ready(shell: &Entity<ShellView>, cx: &mut VisualTestContext) {
    let library = library(shell, cx);
    wait(cx, |cx| {
        library.read_with(cx, |library, cx| {
            *library.store().read(cx).state() == TemplatesState::Ready
        })
    });
    settle(cx);
}

pub(super) fn rows(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Vec<Row> {
    library(shell, cx).read_with(cx, |library, cx| library.rows(cx))
}

pub(super) fn names(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Vec<String> {
    rows(shell, cx).into_iter().map(|row| row.name).collect()
}

pub(super) fn row(shell: &Entity<ShellView>, name: &str, cx: &mut VisualTestContext) -> Row {
    rows(shell, cx)
        .into_iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no row for {name}"))
}

/// The stored template called `name`.
pub(super) fn stored(
    shell: &Entity<ShellView>,
    name: &str,
    cx: &mut VisualTestContext,
) -> MassTemplate {
    library(shell, cx).read_with(cx, |library, cx| {
        let templates = library.store().read(cx).templates();
        let found = templates.templates().find(|t| t.name() == name);
        found.cloned().expect("stored")
    })
}

pub(super) fn is_fallback(
    shell: &Entity<ShellView>,
    name: &str,
    cx: &mut VisualTestContext,
) -> bool {
    stored(shell, name, cx).is_fallback()
}

pub(super) fn focused(
    shell: &Entity<ShellView>,
    id: Option<MassTemplateId>,
    cx: &mut VisualTestContext,
) -> bool {
    let library = library(shell, cx);
    cx.update(|window, cx| library.read(cx).is_focused(id, window))
}

/// Chooses row `at` of the menu of the template called `name`.
pub(super) fn choose(cx: &mut VisualTestContext, name: &str, at: usize) {
    let trigger: &'static str = format!("button-More actions for {name}").leak();
    click(cx, trigger);
    click(cx, format!("choice-{at}").leak());
    settle(cx);
}

pub(super) fn wait_toast(shell: &Entity<ShellView>, text: &str, cx: &mut VisualTestContext) {
    for _ in 0..200 {
        cx.run_until_parked();
        if toasts(shell, cx).iter().any(|toast| toast == text) {
            settle(cx);
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("no toast {text:?}, only {:?}", toasts(shell, cx));
}

/// Archives the Cebuano fallback called `name` and waits until that is saved.
/// A second write before then would be refused.
pub(super) fn archive_fallback(shell: &Entity<ShellView>, name: &str, cx: &mut VisualTestContext) {
    choose(cx, name, 3);
    let told = format!(
        "Archived {name}. New Celebrations won\u{2019}t offer it. \
         Cebuano has no fallback until another is chosen."
    );
    wait_toast(shell, &told, cx);
}

/// Replaces the name in the open dialog and takes its primary action.
pub(super) fn name_it(cx: &mut VisualTestContext, name: &str) {
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(name);
    settle(cx);
    press(cx, "enter");
}

/// Why the open dialog's primary action is unavailable, if it is.
pub(super) fn refused(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Option<String> {
    let library = library(shell, cx);
    library.read_with(cx, |library, cx| {
        let dialog = library.naming().expect("a naming dialog");
        let availability = dialog.read(cx).availability(cx);
        availability.reason().map(ToString::to_string)
    })
}

/// Templates held in memory, so damage and failures can be arranged.
#[derive(Default)]
pub(super) struct Fake {
    pub library: RefCell<MassTemplates>,
    pub damaged: RefCell<Vec<DamagedMassTemplate>>,
    pub fail_reads: Cell<bool>,
    pub fail_writes: Cell<bool>,
    /// Refuses only the change of fallback.
    pub fail_fallback: Cell<bool>,
    /// Named as the previous holder of the role, as a damaged one would be.
    pub previous: Cell<Option<MassTemplateId>>,
    /// Lists every template twice, which no library accepts.
    pub listed_twice: Cell<bool>,
    /// While set, a write is not answered until its sender is dropped.
    pub hold_writes: RefCell<Option<async_channel::Receiver<()>>>,
    /// Every template's History, oldest first; restores read from it.
    pub versions: RefCell<Vec<MassTemplateHistoryEntry>>,
    /// The same as `hold_writes`, for reading History.
    pub hold_history: RefCell<Option<async_channel::Receiver<()>>>,
    /// How many restores were sent.
    pub restores: Cell<usize>,
    /// How many plans every template made; unset, the count can't be read.
    pub made: Cell<Option<usize>>,
}

impl Fake {
    pub fn with(drafts: Vec<MassTemplateDraft>) -> Rc<Self> {
        let fake = Self::default();
        for draft in drafts {
            let mut library = fake.library.borrow_mut();
            let id = MassTemplateId::from_entity(fresh_entity());
            let revision = RevisionId::from_entity(fresh_entity());
            library.create(id, revision, draft).expect("template");
        }
        Rc::new(fake)
    }

    pub fn id(&self, name: &str) -> MassTemplateId {
        let library = self.library.borrow();
        let found = library.templates().find(|t| t.name() == name);
        found.expect("template").id()
    }

    /// Holds writes until the returned sender is dropped.
    pub fn hold(&self) -> async_channel::Sender<()> {
        let (open, shut) = async_channel::bounded(1);
        *self.hold_writes.borrow_mut() = Some(shut);
        open
    }

    fn write<T: 'static>(
        &self,
        failed: bool,
        change: impl FnOnce(&mut MassTemplates) -> T,
    ) -> StoreFuture<T> {
        let answer = (!failed && !self.fail_writes.get())
            .then(|| change(&mut self.library.borrow_mut()))
            .ok_or(StorageError::Busy);
        let gate = self.hold_writes.borrow().clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.recv().await;
            }
            answer
        })
    }
}

/// Writes `content` as the new state of template `id`.
fn put(
    library: &mut MassTemplates,
    id: MassTemplateId,
    content: MassTemplateContent,
) -> MassTemplateRecord {
    let revision = || RevisionId::from_entity(fresh_entity());
    library
        .edit_sections(id, revision(), |sections| {
            *sections = content.sections;
            Ok(())
        })
        .expect("sections");
    library.rename(id, revision(), &content.name).expect("name");
    library
        .edit_details(id, revision(), content.details)
        .expect("details");
    record_of(library.template(id).expect("template"))
}

fn record_of(template: &MassTemplate) -> MassTemplateRecord {
    let at = Timestamp::from_millis(0);
    MassTemplateRecord {
        template: template.clone(),
        created_at: at,
        archived_at: template.is_archived().then_some(at),
        edited_at: at,
    }
}

impl TemplateSource for Fake {
    fn templates(&self) -> StoreFuture<MassTemplateList> {
        let library = self.library.borrow();
        let mut templates: Vec<_> = library.templates().map(record_of).collect();
        if self.listed_twice.get() {
            templates.extend(templates.clone());
        }
        let list = MassTemplateList {
            templates,
            damaged: self.damaged.borrow().clone(),
        };
        let failed = self.fail_reads.get();
        Box::pin(async move {
            if failed {
                Err(StorageError::Busy)
            } else {
                Ok(list)
            }
        })
    }

    fn identities(&self) -> StoreFuture<Vec<HydrateReserved>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn create(&self, draft: MassTemplateDraft) -> StoreFuture<MassTemplateRecord> {
        self.write(false, |library| {
            let id = MassTemplateId::from_entity(fresh_entity());
            let revision = RevisionId::from_entity(fresh_entity());
            record_of(library.create(id, revision, draft).expect("template"))
        })
    }

    fn save(
        &self,
        id: MassTemplateId,
        content: MassTemplateContent,
        _: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<MassTemplateRecord> {
        let latest = self
            .library
            .borrow()
            .template(id)
            .expect("template")
            .revision();
        if latest != expected {
            return Box::pin(async move {
                Err(StorageError::StaleRevision {
                    entity_latest: latest,
                })
            });
        }
        self.write(false, |library| put(library, id, content))
    }

    fn choose_fallback(&self, id: MassTemplateId) -> StoreFuture<Option<MassTemplateId>> {
        let previous = self.previous.get();
        self.write(self.fail_fallback.get(), |library| {
            let held = library.choose_fallback(id).expect("fallback");
            previous.or(held)
        })
    }

    fn archive(&self, id: MassTemplateId) -> StoreFuture<()> {
        let damaged = self.set_damaged_archived(id, true);
        self.write(false, |library| {
            if !damaged {
                library.archive(id).expect("archive");
            }
        })
    }

    fn unarchive(&self, id: MassTemplateId) -> StoreFuture<()> {
        let damaged = self.set_damaged_archived(id, false);
        self.write(false, |library| {
            if !damaged {
                library.restore(id).expect("restore");
            }
        })
    }

    fn history(&self, _: MassTemplateId) -> StoreFuture<Vec<MassTemplateHistoryEntry>> {
        let versions = self.versions.borrow().clone();
        let gate = self.hold_history.borrow().clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.recv().await;
            }
            Ok(versions)
        })
    }

    fn link_names(&self) -> StoreFuture<LinkNames> {
        Box::pin(async { Ok(LinkNames::default()) })
    }

    fn plans_made(&self, _: MassTemplateId) -> StoreFuture<usize> {
        let made = self.made.get().ok_or(StorageError::Busy);
        Box::pin(async move { made })
    }

    fn restore(
        &self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> StoreFuture<MassTemplateRecord> {
        self.restores.set(self.restores.get() + 1);
        let content = self
            .versions
            .borrow()
            .iter()
            .find(|entry| entry.id == revision)
            .and_then(|entry| entry.revision.as_ref().ok())
            .map(|revision| revision.content.clone());
        let held = self
            .library
            .borrow()
            .templates()
            .find(|template| template.revision() == expected)
            .map(MassTemplate::id);
        let (Some(content), Some(id)) = (content, held) else {
            return Box::pin(async { Err(StorageError::Busy) });
        };
        self.write(false, |library| put(library, id, content))
    }
}

impl Fake {
    fn set_damaged_archived(&self, id: MassTemplateId, archived: bool) -> bool {
        let mut damaged = self.damaged.borrow_mut();
        let found = damaged.iter_mut().find(|template| template.id == id);
        found.is_some_and(|template| {
            template.is_archived = archived;
            template.is_fallback &= !archived;
            true
        })
    }
}

pub(super) fn damaged(n: u8, is_fallback: bool) -> DamagedMassTemplate {
    DamagedMassTemplate {
        id: MassTemplateId::from_entity(entity(n)),
        error: StorageError::RevisionIntegrity {
            id: RevisionId::from_entity(entity(n)),
        },
        is_fallback,
        is_archived: false,
        edited_at: None,
    }
}

pub(super) fn over(
    cx: &mut TestAppContext,
    fake: Rc<Fake>,
) -> (Entity<ShellView>, &mut VisualTestContext) {
    let store = cx.new(|cx| LibraryStore::with_library(Default::default(), cx));
    let (shell, vcx) = open_shell(cx, store);
    shell.update(vcx, |shell, cx| shell.set_template_source(fake, cx));
    settle(vcx);
    (shell, vcx)
}

mod actions;
mod editor;
mod history;
mod page;
mod panes;
mod restoring;
mod writes;
