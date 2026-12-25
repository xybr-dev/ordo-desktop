//! Behaviour of the Theme Library through the shell that hosts it, over a real
//! parish store, with a test double for damage and storage failures.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use domain::{
    identity::{ManagedAssetId, RevisionId, ThemeId},
    themes::{Background, DegradedCause, FocalPoint, Rgb, Theme, ThemeSettings, ordo_black},
};
use gpui::{AppContext as _, Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use storage::{
    AssetUpload, DamagedTheme, NewTheme, StorageError, ThemeHistoryEntry, ThemeList, ThemeRecord,
};

use super::{
    ThemeLibrary,
    cards::{ARCHIVE_DEFAULT_REASON, Card, CardAction, DAMAGED, Status},
    store::{PlanCounts, ThemeLibrarySource, ThemesState},
};
use crate::{
    BUILD_IDENTITY,
    shell::{ShellView, rail::Destination},
    songs::{
        LibraryStore, StorageSlot,
        choirs::tests::{click, open_parish, present, temp_dir, wait},
        lyrics::tests::{dialog, entity, toasts},
    },
    themes::{
        self, parish_theme,
        runtime::{Picture, StoreFuture, ThemeSource},
        tests::{large, png, record, settings, store_default},
    },
};

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn press(cx: &mut VisualTestContext, keys: &str) {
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

fn open_shell(
    cx: &mut TestAppContext,
    store: Entity<LibraryStore>,
) -> (Entity<ShellView>, &mut VisualTestContext) {
    open_shell_at(cx, store, Destination::Themes)
}

fn open_shell_at(
    cx: &mut TestAppContext,
    store: Entity<LibraryStore>,
    destination: Destination,
) -> (Entity<ShellView>, &mut VisualTestContext) {
    cx.update(crate::init_ui).expect("ui");
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = ShellView::new(BUILD_IDENTITY, window, cx);
        shell.set_library_store(store, window, cx);
        shell.open(destination, window, cx);
        window.activate_window();
        let focus = shell.focus_handle(cx);
        window.focus(&focus, cx);
        shell
    });
    cx.simulate_resize(size(px(1920.0), px(1080.0)));
    settle(cx);
    (shell, cx)
}

/// The Library over a fresh, real parish store.
fn parish<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
) -> (
    PathBuf,
    StorageSlot,
    Entity<ShellView>,
    &'a mut VisualTestContext,
) {
    cx.executor().allow_parking();
    let dir = temp_dir(tag);
    let (slot, store) = open_parish(cx, &dir);
    cx.update(|cx| {
        themes::install(slot.clone(), cx);
        themes::follow(&store, cx);
    });
    let (shell, vcx) = open_shell(cx, store);
    wait_ready(&shell, vcx);
    (dir, slot, shell, vcx)
}

fn close(cx: &mut VisualTestContext, slot: &StorageSlot, dir: &Path) {
    cx.foreground_executor().block_test(slot.shutdown());
    let _ = std::fs::remove_dir_all(dir);
}

fn library(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Entity<ThemeLibrary> {
    shell.read_with(cx, |shell, _| shell.themes().clone())
}

fn wait_ready(shell: &Entity<ShellView>, cx: &mut VisualTestContext) {
    let library = library(shell, cx);
    wait(cx, |cx| {
        library.read_with(cx, |library, cx| {
            *library.store().read(cx).state() == ThemesState::Ready
        })
    });
    settle(cx);
}

fn system(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Card {
    library(shell, cx).read_with(cx, |library, cx| library.system_card(cx))
}

fn cards(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Vec<Card> {
    library(shell, cx).read_with(cx, |library, cx| library.parish_cards(cx))
}

fn names(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Vec<String> {
    cards(shell, cx).into_iter().map(|card| card.name).collect()
}

fn id_of(shell: &Entity<ShellView>, name: &str, cx: &mut VisualTestContext) -> ThemeId {
    cards(shell, cx)
        .into_iter()
        .find(|card| card.name == name)
        .and_then(|card| card.id)
        .unwrap_or_else(|| panic!("no card for {name}"))
}

fn focused(shell: &Entity<ShellView>, id: Option<ThemeId>, cx: &mut VisualTestContext) -> bool {
    let library = library(shell, cx);
    cx.update(|window, cx| library.read(cx).card_is_focused(id, window))
}

/// Chooses row `at` of the menu of the card named `name`.
fn choose(cx: &mut VisualTestContext, name: &str, at: usize) {
    let trigger: &'static str = format!("button-More actions for {name}").leak();
    click(cx, trigger);
    click(cx, format!("choice-{at}").leak());
    settle(cx);
}

fn wait_toast(shell: &Entity<ShellView>, text: &str, cx: &mut VisualTestContext) {
    wait(cx, |cx| toasts(shell, cx).iter().any(|toast| toast == text));
    settle(cx);
}

/// Replaces the name in the open dialog and takes its primary action.
fn name_it(cx: &mut VisualTestContext, name: &str) {
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(name);
    press(cx, "enter");
}

/// Creates a parish Theme from the header and waits for it.
fn create(shell: &Entity<ShellView>, name: &str, cx: &mut VisualTestContext) -> ThemeId {
    click(cx, "themes-create");
    settle(cx);
    name_it(cx, name);
    wait_toast(shell, &format!("Created {name}."), cx);
    // The editor of the new Theme is open; back to the cards.
    click(cx, "theme-editor-back");
    settle(cx);
    id_of(shell, name, cx)
}

/// Themes held in memory, so damage and failures can be arranged.
#[derive(Default)]
struct Fake {
    themes: RefCell<Vec<ThemeRecord>>,
    damaged: RefCell<Vec<DamagedTheme>>,
    fail_reads: Cell<bool>,
    fail_writes: Cell<bool>,
    defaults_set: RefCell<Vec<Option<ThemeId>>>,
    /// While set, a write is not answered until its sender is dropped.
    hold_writes: RefCell<Option<async_channel::Receiver<()>>>,
    /// The same for picture reads.
    hold_pictures: RefCell<Option<async_channel::Receiver<()>>>,
    pictures_asked: Cell<usize>,
    /// How many Mass plans are said to use any Theme.
    plans: Cell<usize>,
    /// The History of any Theme; with none, History cannot be read.
    revisions: RefCell<Vec<ThemeHistoryEntry>>,
    /// The same as `hold_writes`, for History reads.
    hold_history: RefCell<Option<async_channel::Receiver<()>>>,
    /// How many restores were asked for.
    restores: Cell<usize>,
    /// How many saves were asked for.
    saves: Cell<usize>,
    /// Answers for the next picture reads; after them there is no picture.
    picture_answers: RefCell<VecDeque<Result<Picture, StorageError>>>,
}

/// Answers once `gate`, if there is one, is opened.
fn held<T: 'static>(
    gate: &RefCell<Option<async_channel::Receiver<()>>>,
    answer: StoreFuture<T>,
) -> StoreFuture<T> {
    let gate = gate.borrow().clone();
    Box::pin(async move {
        if let Some(gate) = gate {
            let _ = gate.recv().await;
        }
        answer.await
    })
}

/// Holds what is asked through `gate` until the returned sender is dropped.
fn hold(gate: &RefCell<Option<async_channel::Receiver<()>>>) -> async_channel::Sender<()> {
    let (open, shut) = async_channel::bounded(1);
    *gate.borrow_mut() = Some(shut);
    open
}

fn answer<T: 'static>(failed: bool, value: T) -> StoreFuture<T> {
    Box::pin(async move {
        if failed {
            Err(StorageError::Busy)
        } else {
            Ok(value)
        }
    })
}

impl ThemeSource for Fake {
    fn default_theme(&self) -> StoreFuture<Option<ThemeRecord>> {
        answer(false, None)
    }

    fn picture(&self, _: ManagedAssetId) -> StoreFuture<Picture> {
        self.pictures_asked.set(self.pictures_asked.get() + 1);
        let next = self.picture_answers.borrow_mut().pop_front();
        let next = next.unwrap_or(Ok(Err(DegradedCause::Missing)));
        held(&self.hold_pictures, Box::pin(async move { next }))
    }
}

impl ThemeLibrarySource for Fake {
    fn themes(&self) -> StoreFuture<ThemeList> {
        let list = ThemeList {
            themes: self.themes.borrow().clone(),
            damaged: self.damaged.borrow().clone(),
        };
        answer(self.fail_reads.get(), list)
    }

    fn create(&self, new: NewTheme) -> StoreFuture<ThemeRecord> {
        let mut made = record(new.settings.clone(), 200, false);
        made.is_parish_default = false;
        made.theme = Theme::new(
            made.theme.id(),
            &new.name,
            new.settings,
            made.theme.revision(),
        )
        .expect("theme");
        if !self.fail_writes.get() {
            self.themes.borrow_mut().push(made.clone());
        }
        held(&self.hold_writes, answer(self.fail_writes.get(), made))
    }

    fn rename(&self, _: ThemeId, _: String, _: RevisionId) -> StoreFuture<ThemeRecord> {
        Box::pin(async { Err(StorageError::Busy) })
    }

    fn save(
        &self,
        id: ThemeId,
        mut settings: ThemeSettings,
        picture: Option<AssetUpload>,
        _: RevisionId,
    ) -> StoreFuture<ThemeRecord> {
        self.saves.set(self.saves.get() + 1);
        let n = u8::try_from(self.saves.get()).expect("few saves");
        // Storage gives an uploaded picture an identity of its own.
        let held_background = settings.background().clone();
        if picture.is_some()
            && let Background::Image {
                focal,
                overlay,
                fallback,
                ..
            } = held_background
        {
            settings = settings.with_background(Background::Image {
                asset: ManagedAssetId::from_entity(entity(100 + n)),
                focal,
                overlay,
                fallback,
            });
        }
        let revision = RevisionId::from_entity(entity(100 + n));
        let mut themes = self.themes.borrow_mut();
        let held_record = themes
            .iter_mut()
            .find(|record| record.theme.id() == id)
            .filter(|_| !self.fail_writes.get());
        let saved: StoreFuture<ThemeRecord> = match held_record {
            Some(record) => {
                if picture.is_some() {
                    record.background = themes::tests::record(settings.clone(), n, true).background;
                }
                record.theme =
                    Theme::new(id, record.theme.name(), settings, revision).expect("theme");
                let saved = record.clone();
                Box::pin(async move { Ok(saved) })
            }
            None => Box::pin(async { Err(StorageError::Busy) }),
        };
        held(&self.hold_writes, saved)
    }

    fn restore(&self, revision: RevisionId, _: RevisionId) -> StoreFuture<ThemeRecord> {
        self.restores.set(self.restores.get() + 1);
        let found = self
            .revisions
            .borrow()
            .iter()
            .find(|entry| entry.id == revision)
            .and_then(|entry| entry.revision.as_ref().ok().cloned());
        let Some(found) = found.filter(|_| !self.fail_writes.get()) else {
            return Box::pin(async { Err(StorageError::Busy) });
        };
        let id = found.theme.id();
        let theme = Theme::new(
            id,
            found.theme.name(),
            found.theme.settings().clone(),
            RevisionId::from_entity(entity(150)),
        )
        .expect("theme");
        let made = ThemeRecord {
            theme,
            background: None,
            created_at: found.created_at,
            archived_at: None,
            is_parish_default: false,
        };
        let mut themes = self.themes.borrow_mut();
        themes.retain(|record| record.theme.id() != id);
        themes.push(made.clone());
        self.damaged.borrow_mut().retain(|theme| theme.id != id);
        held(&self.hold_writes, Box::pin(async move { Ok(made) }))
    }

    fn mass_plan_counts(&self) -> StoreFuture<PlanCounts> {
        let plans = self.plans.get();
        let mut counts: PlanCounts = self
            .themes
            .borrow()
            .iter()
            .map(|record| (record.theme.id(), plans))
            .collect();
        counts.insert(ordo_black().id(), plans);
        answer(false, counts)
    }

    fn history(&self, _: ThemeId) -> StoreFuture<Vec<ThemeHistoryEntry>> {
        let revisions = self.revisions.borrow().clone();
        held(&self.hold_history, answer(revisions.is_empty(), revisions))
    }

    fn set_default(&self, id: Option<ThemeId>) -> StoreFuture<()> {
        self.defaults_set.borrow_mut().push(id);
        if !self.fail_writes.get() {
            for theme in self.damaged.borrow_mut().iter_mut() {
                theme.is_parish_default = Some(theme.id) == id;
            }
        }
        held(&self.hold_writes, answer(self.fail_writes.get(), ()))
    }

    fn archive(&self, _: ThemeId) -> StoreFuture<()> {
        answer(self.fail_writes.get(), ())
    }

    fn unarchive(&self, _: ThemeId) -> StoreFuture<()> {
        answer(self.fail_writes.get(), ())
    }
}

fn over(cx: &mut TestAppContext, fake: Rc<Fake>) -> (Entity<ShellView>, &mut VisualTestContext) {
    let store = cx.new(|cx| LibraryStore::with_library(Default::default(), cx));
    let (shell, vcx) = open_shell(cx, store);
    shell.update(vcx, |shell, cx| shell.set_theme_source(fake, cx));
    settle(vcx);
    (shell, vcx)
}

fn pictured_record() -> ThemeRecord {
    let background = Background::Image {
        asset: ManagedAssetId::from_entity(entity(9)),
        focal: FocalPoint::new(50, 50).expect("percent"),
        overlay: None,
        fallback: Rgb::BLACK,
    };
    let mut record = record(settings(&[96], background), 4, true);
    record.is_parish_default = false;
    record
}

fn damaged(n: u8, is_parish_default: bool) -> DamagedTheme {
    DamagedTheme {
        id: ThemeId::from_entity(entity(n)),
        error: StorageError::RevisionIntegrity {
            id: RevisionId::from_entity(entity(n)),
        },
        is_parish_default,
        archived: false,
    }
}

/// A parish Theme that is not the default, told apart by `n`.
fn plain_record(n: u8) -> ThemeRecord {
    let mut record = record(large(), n, false);
    record.is_parish_default = false;
    record
}

fn description(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |shell, cx| {
        let text = shell.overlays().top_description(cx);
        text.map(|text| text.to_string())
    })
}

fn has_picture(shell: &Entity<ShellView>, id: Option<ThemeId>, cx: &mut VisualTestContext) -> bool {
    library(shell, cx).read_with(cx, |library, cx| {
        library.store().read(cx).specimen(id).frame.is_some()
    })
}

/// Another writer renames a Theme behind the Library's back.
fn rename_elsewhere(
    shell: &Entity<ShellView>,
    slot: &StorageSlot,
    id: ThemeId,
    name: &str,
    cx: &mut VisualTestContext,
) {
    let from = library(shell, cx).read_with(cx, |library, cx| {
        let list = library.store().read(cx).list();
        let record = list.themes.iter().find(|record| record.theme.id() == id);
        record.expect("listed").theme.revision()
    });
    let renamed = slot
        .with(|storage| storage.rename_theme(id, name.to_owned(), from))
        .expect("open");
    cx.foreground_executor()
        .block_test(renamed)
        .expect("renamed");
}

/// Lets every confirmation toast, and its Undo, run out.
fn expire_toasts(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_secs(60));
    settle(cx);
}

mod actions;
mod appearance;
mod editor;
mod history;
mod page;
mod writes;
