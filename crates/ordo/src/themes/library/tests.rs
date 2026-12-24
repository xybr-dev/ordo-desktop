//! Behaviour of the Theme Library through the shell that hosts it, over a real
//! parish store, with a test double for damage and storage failures.

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
};

use domain::{
    identity::{ManagedAssetId, RevisionId, ThemeId},
    themes::{Background, DegradedCause, FocalPoint, Rgb, Theme, ordo_black},
};
use gpui::{AppContext as _, Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use storage::{DamagedTheme, NewTheme, StorageError, ThemeList, ThemeRecord};

use super::{
    ThemeLibrary,
    cards::{ARCHIVE_DEFAULT_REASON, Card, CardAction, DAMAGED, Status},
    store::{ThemeLibrarySource, ThemesState},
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
        tests::{large, record, settings, store_default},
    },
};

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..10 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(60));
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
    cx.update(crate::init_ui).expect("ui");
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = ShellView::new(BUILD_IDENTITY, window, cx);
        shell.set_library_store(store, window, cx);
        shell.open(Destination::Themes, window, cx);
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
    id_of(shell, name, cx)
}

#[gpui::test]
fn a_fresh_parish_shows_ordo_black_as_built_in_default_and_offers_to_create(
    cx: &mut TestAppContext,
) {
    let (dir, slot, shell, vcx) = parish(cx, "library-first-run");
    let black = system(&shell, vcx);
    assert_eq!(black.name, "Ordo Black");
    assert_eq!(black.statuses, [Status::BuiltIn, Status::ParishDefault]);
    assert_eq!(
        black.accessible_name(),
        "Ordo Black. Not used yet. Built in. Parish default."
    );
    let actions: Vec<_> = black.menu.iter().map(|(action, _)| *action).collect();
    assert_eq!(actions, [CardAction::Duplicate, CardAction::SetDefault]);
    assert!(black.menu[1].1.is_disabled());
    assert!(present(vcx, "theme-card-Ordo Black"));
    assert!(present(vcx, "themes-empty"));
    assert!(present(vcx, "themes-empty-create"));
    assert!(!present(vcx, "themes-show-archived"));
    let store = library(&shell, vcx).read_with(vcx, |library, _| library.store().clone());
    wait(vcx, |cx| {
        store.read_with(cx, |store, _| store.specimen(None).frame.is_some())
    });
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn create_parish_theme_names_a_copy_of_ordo_black_and_focuses_its_card(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-create");
    click(vcx, "themes-empty-create");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Create parish theme"));
    let prefill = library(&shell, vcx).read_with(vcx, |library, cx| {
        let naming = library.naming().expect("open").read(cx);
        naming.field().value(cx).to_string()
    });
    assert_eq!(prefill, "Parish theme");
    name_it(vcx, "  Parish Dark  ");
    wait_toast(&shell, "Created Parish Dark.", vcx);
    assert_eq!(names(&shell, vcx), ["Parish Dark"]);
    let id = id_of(&shell, "Parish Dark", vcx);
    let library = library(&shell, vcx);
    library.read_with(vcx, |library, cx| {
        assert_eq!(library.selected(), Some(Some(id)));
        let list = library.store().read(cx).list();
        assert_eq!(list.themes[0].theme.settings(), ordo_black().settings());
    });
    assert!(focused(&shell, Some(id), vcx));
    assert_eq!(dialog(&shell, vcx), None);
    assert!(!present(vcx, "themes-empty"));
    assert_eq!(
        cards(&shell, vcx)[0].accessible_name(),
        "Parish Dark. Not used yet."
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn duplicating_ordo_black_suggests_a_copy_name_and_a_blank_name_creates_nothing(
    cx: &mut TestAppContext,
) {
    let (dir, slot, shell, vcx) = parish(cx, "library-duplicate");
    choose(vcx, "Ordo Black", 0);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Duplicate Ordo Black"));
    name_it(vcx, "   ");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Duplicate Ordo Black"));
    assert!(names(&shell, vcx).is_empty());
    press(vcx, "escape");
    settle(vcx);
    assert!(focused(&shell, None, vcx), "Cancel returns to the card");

    choose(vcx, "Ordo Black", 0);
    press(vcx, "enter");
    wait_toast(&shell, "Created Ordo Black copy.", vcx);
    assert_eq!(names(&shell, vcx), ["Ordo Black copy"]);
    // A name may be used twice.
    choose(vcx, "Ordo Black copy", 1);
    name_it(vcx, "Ordo Black copy");
    wait(vcx, |cx| names(&shell, cx).len() == 2);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_theme_is_renamed_and_focus_returns_to_its_card(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-rename");
    let id = create(&shell, "Feast", vcx);
    choose(vcx, "Feast", 0);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Rename Theme"));
    name_it(vcx, "Fiesta");
    wait_toast(&shell, "Renamed to Fiesta.", vcx);
    assert_eq!(names(&shell, vcx), ["Fiesta"]);
    assert!(focused(&shell, Some(id), vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_parish_default_is_set_and_given_back_and_slides_follow_it(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = temp_dir("library-default");
    let (slot, store) = open_parish(cx, &dir);
    store_default(cx, &slot, large(), None);
    let off = slot
        .with(|storage| storage.set_default_theme(None))
        .expect("open");
    cx.foreground_executor().block_test(off).expect("black");
    cx.update(|cx| {
        themes::install(slot.clone(), cx);
        themes::follow(&store, cx);
    });
    let (shell, vcx) = open_shell(cx, store);
    wait_ready(&shell, vcx);
    let id = id_of(&shell, "Parish", vcx);
    let black = vcx.update(|_, cx| parish_theme(cx).theme().clone());

    choose(vcx, "Parish", 2);
    wait_toast(
        &shell,
        "Parish is the parish default for new Mass plans.",
        vcx,
    );
    assert_eq!(cards(&shell, vcx)[0].statuses, [Status::ParishDefault]);
    assert_eq!(system(&shell, vcx).statuses, [Status::BuiltIn]);
    assert!(focused(&shell, Some(id), vcx));
    // What the Songs preview composes with has changed.
    wait(vcx, |cx| {
        cx.update(|_, cx| parish_theme(cx).id() == Some(id))
    });
    assert!(vcx.update(|_, cx| *parish_theme(cx).theme() != black));

    choose(vcx, "Ordo Black", 1);
    wait_toast(
        &shell,
        "Ordo Black is the parish default for new Mass plans.",
        vcx,
    );
    wait(vcx, |cx| cx.update(|_, cx| parish_theme(cx).id().is_none()));
    assert!(vcx.update(|_, cx| *parish_theme(cx).theme() == black));
    assert_eq!(
        system(&shell, vcx).statuses,
        [Status::BuiltIn, Status::ParishDefault]
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_parish_default_cannot_be_archived_until_another_is_chosen(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-refused");
    create(&shell, "Feast", vcx);
    choose(vcx, "Feast", 2);
    wait(vcx, |cx| {
        cards(&shell, cx)[0].statuses == [Status::ParishDefault]
    });
    let archive = cards(&shell, vcx)[0].menu[3].clone();
    assert_eq!(archive.0, CardAction::Archive);
    assert_eq!(
        archive.1.reason().map(|reason| reason.as_ref()),
        Some(ARCHIVE_DEFAULT_REASON)
    );
    choose(vcx, "Feast", 3);
    assert_eq!(names(&shell, vcx), ["Feast"]);
    assert!(!present(vcx, "themes-show-archived"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn archive_offers_undo_and_an_archived_theme_is_shown_and_restored(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-archive");
    let first = create(&shell, "Advent", vcx);
    let second = create(&shell, "Lent", vcx);
    let toast = "Archived Advent. Mass plans that use it keep it.";

    choose(vcx, "Advent", 3);
    wait_toast(&shell, toast, vcx);
    assert_eq!(names(&shell, vcx), ["Lent"]);
    assert!(
        focused(&shell, Some(second), vcx),
        "the neighbor takes over"
    );
    click(vcx, "button-Undo");
    wait(vcx, |cx| names(&shell, cx).len() == 2);
    settle(vcx);
    assert!(focused(&shell, Some(first), vcx));

    choose(vcx, "Advent", 3);
    wait(vcx, |cx| names(&shell, cx) == ["Lent"]);
    settle(vcx);
    click(vcx, "themes-show-archived");
    settle(vcx);
    let advent = cards(&shell, vcx).remove(0);
    assert_eq!(advent.statuses, [Status::Archived]);
    assert!(advent.menu.is_empty() && advent.restore);
    click(vcx, "button-Restore");
    wait_toast(&shell, "Restored Advent.", vcx);
    assert_eq!(cards(&shell, vcx)[0].statuses, []);
    assert!(focused(&shell, Some(first), vcx));
    assert!(!present(vcx, "themes-show-archived"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn every_action_is_reachable_by_keyboard_and_focus_returns_to_the_card(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-keyboard");
    let tab_to_card = |vcx: &mut VisualTestContext, id| {
        for _ in 0..40 {
            if focused(&shell, id, vcx) {
                return;
            }
            press(vcx, "tab");
        }
        panic!("the card was never reached by Tab");
    };
    tab_to_card(vcx, None);
    // The menu follows its card; its first row is Duplicate.
    press(vcx, "tab enter");
    settle(vcx);
    press(vcx, "enter");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Duplicate Ordo Black"));
    name_it(vcx, "Keys");
    wait_toast(&shell, "Created Keys.", vcx);
    let id = id_of(&shell, "Keys", vcx);
    assert!(focused(&shell, Some(id), vcx));
    press(vcx, "tab enter");
    settle(vcx);
    press(vcx, "enter");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Rename Theme"));
    press(vcx, "escape");
    settle(vcx);
    assert!(focused(&shell, Some(id), vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn cards_and_their_menus_stay_inside_a_narrow_window_at_200_percent(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-narrow");
    create(&shell, "Feast", vcx);
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    for selector in ["theme-card-Feast", "button-More actions for Feast"] {
        let bounds = vcx.debug_bounds(selector).expect("drawn");
        assert!(bounds.right() <= px(1366.0), "{selector} is cut off");
    }
    close(vcx, &slot, &dir);
}

/// Themes held in memory, so damage and failures can be arranged.
#[derive(Default)]
struct Fake {
    themes: RefCell<Vec<ThemeRecord>>,
    damaged: RefCell<Vec<DamagedTheme>>,
    fail_reads: Cell<bool>,
    fail_writes: Cell<bool>,
    defaults_set: RefCell<Vec<Option<ThemeId>>>,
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
        answer(false, Err(DegradedCause::Missing))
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

    fn create(&self, _: NewTheme) -> StoreFuture<ThemeRecord> {
        answer(true, self.themes.borrow()[0].clone())
    }

    fn rename(&self, _: ThemeId, _: String, _: RevisionId) -> StoreFuture<ThemeRecord> {
        answer(true, self.themes.borrow()[0].clone())
    }

    fn set_default(&self, id: Option<ThemeId>) -> StoreFuture<()> {
        self.defaults_set.borrow_mut().push(id);
        if !self.fail_writes.get() {
            for theme in self.damaged.borrow_mut().iter_mut() {
                theme.is_parish_default = Some(theme.id) == id;
            }
        }
        answer(self.fail_writes.get(), ())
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

#[gpui::test]
fn damaged_and_degraded_themes_are_marked_and_hide_no_other(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    let mut sound = record(large(), 3, false);
    sound.is_parish_default = false;
    sound.theme = Theme::new(
        sound.theme.id(),
        "Sound",
        sound.theme.settings().clone(),
        sound.theme.revision(),
    )
    .expect("theme");
    *fake.themes.borrow_mut() = vec![sound, pictured_record()];
    *fake.damaged.borrow_mut() = vec![damaged(7, true)];
    let (shell, vcx) = over(cx, fake.clone());

    wait(vcx, |cx| {
        cards(&shell, cx)[1].statuses == [Status::Degraded]
    });
    assert_eq!(names(&shell, vcx), ["Sound", "Parish", DAMAGED]);
    let broken = cards(&shell, vcx).remove(2);
    assert_eq!(broken.statuses, [Status::ParishDefault]);
    let actions: Vec<_> = broken.menu.iter().map(|(action, _)| *action).collect();
    assert_eq!(actions, [CardAction::Archive, CardAction::SetOrdoBlack]);
    assert!(broken.menu[0].1.reason().is_some());
    assert_eq!(system(&shell, vcx).statuses, [Status::BuiltIn]);

    settle(vcx);
    choose(vcx, DAMAGED, 1);
    wait(vcx, |cx| {
        system(&shell, cx).statuses.contains(&Status::ParishDefault)
    });
    assert_eq!(*fake.defaults_set.borrow(), [None]);
    let broken = cards(&shell, vcx).remove(2);
    assert_eq!(broken.menu.len(), 1);
    assert!(broken.menu[0].1.is_available());
}

#[gpui::test]
fn a_failed_write_says_so_and_keeps_what_was_typed(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    let mut held = record(large(), 3, false);
    held.is_parish_default = false;
    *fake.themes.borrow_mut() = vec![held];
    fake.fail_writes.set(true);
    let (shell, vcx) = over(cx, fake.clone());
    let failure = "Couldn't save. The change couldn\u{2019}t be written to the parish database.";

    click(vcx, "themes-create");
    settle(vcx);
    name_it(vcx, "Feast");
    wait_toast(&shell, failure, vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Create parish theme"));
    assert_eq!(names(&shell, vcx), ["Parish"]);
    press(vcx, "escape");
    settle(vcx);

    choose(vcx, "Parish", 3);
    settle(vcx);
    assert_eq!(names(&shell, vcx), ["Parish"]);
    assert!(
        toasts(&shell, vcx)
            .iter()
            .all(|t| !t.starts_with("Archived"))
    );
}

#[gpui::test]
fn an_unreadable_list_keeps_ordo_black_and_can_be_tried_again(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    fake.fail_reads.set(true);
    let (shell, vcx) = over(cx, fake.clone());
    assert!(present(vcx, "themes-unavailable"));
    assert!(present(vcx, "theme-card-Ordo Black"));
    // Nothing is claimed about the default while it is unknown.
    assert_eq!(system(&shell, vcx).statuses, [Status::BuiltIn]);
    fake.fail_reads.set(false);
    click(vcx, "button-Try again");
    settle(vcx);
    assert!(present(vcx, "themes-empty"));
}

#[gpui::test]
fn without_a_parish_library_only_ordo_black_shows_and_nothing_can_be_written(
    cx: &mut TestAppContext,
) {
    let store = cx.new(|cx| LibraryStore::unavailable("The disk is missing.", cx));
    let (shell, vcx) = open_shell(cx, store);
    assert!(present(vcx, "themes-unavailable"));
    assert!(present(vcx, "theme-card-Ordo Black"));
    assert!(!present(vcx, "button-Try again"));
    assert!(system(&shell, vcx).menu.is_empty());
    click(vcx, "themes-create");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx), None);
}
