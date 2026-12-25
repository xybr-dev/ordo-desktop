//! Theme History, restoring a version, and the task's end to end run through
//! the page, over a real parish store, or over themes held in memory where a
//! failure or a slow answer has to be arranged.

use std::{path::PathBuf, sync::Arc};

use domain::{
    revisions::RevisionKind,
    themes::{Alignment, GroupChange, TextGroup, ThemeSettings, ordo_black},
};
use presentation::state::LiveState;
use storage::{ThemeHistoryEntry, ThemeRevision};

use super::{
    appearance::{close_pop_up, offer, tall_png, type_code, wait_picture, with_picker},
    editor::plan,
    *,
};
use crate::{
    shell::tests::recovery_startup::{interrupted_session, use_projector},
    songs::lyrics::tests::at,
    themes::{editor::ThemeEditor, library::store::ThemeWrite},
};

const SAVE_GUARD: &str = "Save changes before restoring?";

fn editor(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> Entity<ThemeEditor> {
    library(shell, cx).read_with(cx, |library, _| library.editor().expect("editing").clone())
}

fn staged(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> ThemeSettings {
    editor(shell, cx).read_with(cx, |editor, _| editor.staged().clone())
}

fn stored(slot: &StorageSlot, id: ThemeId, cx: &mut VisualTestContext) -> ThemeRecord {
    let read = slot.with(|storage| storage.theme(id)).expect("open");
    cx.foreground_executor().block_test(read).expect("theme")
}

fn versions(slot: &StorageSlot, id: ThemeId, cx: &mut VisualTestContext) -> Vec<ThemeHistoryEntry> {
    let read = slot
        .with(|storage| storage.theme_history(id))
        .expect("open");
    cx.foreground_executor().block_test(read).expect("history")
}

fn settings_at(
    slot: &StorageSlot,
    id: ThemeId,
    at: usize,
    cx: &mut VisualTestContext,
) -> ThemeSettings {
    let entry = versions(slot, id, cx).swap_remove(at);
    let revision = entry.revision.expect("readable");
    revision.theme.settings().clone()
}

fn pick(cx: &mut VisualTestContext, selector: &str) {
    click(cx, selector.to_owned().leak());
    settle(cx);
}

fn wait_dialog(shell: &Entity<ShellView>, cx: &mut VisualTestContext, title: &str) {
    wait(cx, |cx| dialog(shell, cx).as_deref() == Some(title));
    settle(cx);
}

fn wait_shown(cx: &mut VisualTestContext, selector: &'static str) {
    wait(cx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, selector)
    });
    settle(cx);
}

fn wait_versions(cx: &mut VisualTestContext, slot: &StorageSlot, id: ThemeId, len: usize) {
    wait(cx, |cx| versions(slot, id, cx).len() == len);
    settle(cx);
}

/// Creates "Parish Dark" and opens it.
fn edit_new(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> ThemeId {
    let id = create(shell, "Parish Dark", cx);
    pick(cx, "theme-open-Parish Dark");
    id
}

/// The bytes of every file of the committed `normal-mass` snapshot.
fn fixture() -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![crate::presenter::fixture_snapshot_dir()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("fixture") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let bytes = std::fs::read(&path).expect("file");
                found.push((path, bytes));
            }
        }
    }
    found.sort();
    found
}

/// One change to what is staged.
fn lighten_lyrics(cx: &mut VisualTestContext) {
    pick(cx, "theme-lyrics-weight-400");
}

fn save(shell: &Entity<ShellView>, slot: &StorageSlot, id: ThemeId, cx: &mut VisualTestContext) {
    let len = versions(slot, id, cx).len() + 1;
    press(cx, "ctrl-s");
    wait_versions(cx, slot, id, len);
    // The editor has taken in what was stored.
    let open = editor(shell, cx);
    wait(cx, |cx| !open.read_with(cx, |editor, _| editor.is_dirty()));
    settle(cx);
}

/// Opens History from the editor, which has `rows` rows, and compares the
/// version of row `at`, counted from the newest.
fn compare_row(cx: &mut VisualTestContext, rows: usize, at: usize) {
    pick(cx, "theme-editor-history");
    let last: &'static str = format!("history-session-{}", rows - 1).leak();
    wait_shown(cx, last);
    pick(cx, &format!("history-session-{at}"));
    pick(cx, &format!("history-revision-{at}-0"));
    wait_shown(cx, "theme-change-0");
}

/// [`compare_row`] of the first version of all, which is the last row.
fn compare_creation(cx: &mut VisualTestContext, rows: usize) {
    compare_row(cx, rows, rows - 1);
}

fn restore_it(cx: &mut VisualTestContext) {
    pick(cx, "button-Restore this version");
    assert!(present(cx, "two-stage-message"));
    pick(cx, "button-Restore entire Theme");
}

#[gpui::test]
fn a_copy_of_ordo_black_is_changed_saved_and_put_back_from_history(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-e2e");
    let snapshot = fixture();
    let picked = with_picker(&shell, vcx);
    pick(vcx, "theme-open-Ordo Black");
    assert!(!present(vcx, "theme-editor-history"), "Ordo Black has none");
    pick(vcx, "theme-editor-duplicate");
    name_it(vcx, "Parish Dark");
    wait_toast(&shell, "Created Parish Dark.", vcx);
    pick(vcx, "theme-editor-back");
    let id = id_of(&shell, "Parish Dark", vcx);
    choose(vcx, "Parish Dark", 2);
    wait_toast(
        &shell,
        "Parish Dark is the parish default for new Mass plans.",
        vcx,
    );
    // A plan with no Theme of its own inherits the parish default.
    plan(&slot, 3, None, vcx);
    let first = stored(&slot, id, vcx);
    pick(vcx, "theme-open-Parish Dark");

    // Type, color, picture and crop, and layout.
    lighten_lyrics(vcx);
    pick(vcx, "tab-1");
    pick(vcx, "theme-color-text");
    type_code(vcx, "#333333");
    assert!(present(vcx, "theme-contrast-text-very-low"));
    close_pop_up(vcx);
    offer(&picked, &dir, "nave.png", &tall_png());
    pick(vcx, "theme-background-picture");
    wait_picture(&shell, vcx);
    pick(vcx, "theme-picture-position");
    press(vcx, "right down");
    settle(vcx);
    pick(vcx, "tab-2");
    pick(vcx, "theme-align-left");

    // Every specimen.
    let open = editor(&shell, vcx);
    for at in 0..11 {
        let before = open.read_with(vcx, |editor, cx| editor.frame(cx));
        pick(vcx, &format!("theme-sample-{at}"));
        wait(vcx, |cx| {
            let drawn = open.read_with(cx, |editor, cx| editor.frame(cx));
            match (&before, &drawn) {
                (Some(held), Some(new)) => !Arc::ptr_eq(held, new),
                (_, new) => new.is_some(),
            }
        });
    }
    let changed = staged(&shell, vcx);
    assert_eq!(changed.layout().alignment, Alignment::Left);
    assert_eq!(changed.group(TextGroup::Lyrics).weight, 400);
    assert_ne!(changed.colors().text, first.theme.settings().colors().text);
    let Background::Image { focal, .. } = changed.background() else {
        panic!("a picture background");
    };
    assert_ne!(*focal, FocalPoint::CENTER);
    save(&shell, &slot, id, vcx);
    // Storage gives the new picture an identity of its own, which the editor
    // takes over; nothing else changes.
    let saved = staged(&shell, vcx);
    let (
        Background::Image { asset, .. },
        Background::Image {
            focal,
            overlay,
            fallback,
            ..
        },
    ) = (saved.background(), changed.background())
    else {
        panic!("picture backgrounds");
    };
    let expected = changed.with_background(Background::Image {
        asset: *asset,
        focal: *focal,
        overlay: *overlay,
        fallback: *fallback,
    });
    assert_eq!(saved, expected);
    assert_eq!(stored(&slot, id, vcx).theme.settings(), &saved);
    let changed = saved;

    // The save's own Undo is gone by the time History is looked at.
    expire_toasts(vcx);
    compare_creation(vcx, 2);
    assert!(present(vcx, "theme-history-version"));
    assert!(present(vcx, "theme-history-current"));
    assert!(!present(vcx, "theme-history-version-fallback"));
    assert_eq!(staged(&shell, vcx), changed, "looking stages nothing");
    restore_it(vcx);
    wait_versions(vcx, &slot, id, 3);

    let restored = stored(&slot, id, vcx);
    assert_eq!(restored.theme.settings(), first.theme.settings());
    assert_eq!(dialog(&shell, vcx), None, "both surfaces closed");
    let last = versions(&slot, id, vcx).pop().expect("a version");
    let last = last.revision.expect("readable");
    assert_eq!(last.kind, RevisionKind::Restoration);
    assert_eq!(last.restored_from, Some(first.theme.revision()));
    // The editor shows it, with nothing to step back through.
    wait(vcx, |cx| staged(&shell, cx) == *first.theme.settings());
    assert!(!present(vcx, "theme-editor-unsaved"));
    press(vcx, "ctrl-z");
    assert_eq!(&staged(&shell, vcx), first.theme.settings());
    // The plan that inherits the default shows the restored revision.
    let revision = restored.theme.revision();
    wait(vcx, |cx| {
        cx.update(|_, cx| parish_theme(cx).revision()) == Some(revision)
    });
    wait_shown(vcx, "button-Undo");
    pick(vcx, "button-Undo");
    wait_versions(vcx, &slot, id, 4);
    assert_eq!(stored(&slot, id, vcx).theme.settings(), &changed);
    assert_eq!(fixture(), snapshot, "a fixture snapshot is not touched");
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn restoring_over_unsaved_changes_asks_to_save_discard_or_stay(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-unsaved");
    let id = edit_new(&shell, vcx);
    let first = stored(&slot, id, vcx);
    lighten_lyrics(vcx);
    save(&shell, &slot, id, vcx);
    pick(vcx, "theme-responses-garamond");

    compare_creation(vcx, 2);
    restore_it(vcx);
    wait_dialog(&shell, vcx, SAVE_GUARD);
    pick(vcx, "button-Keep editing");
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Compare version"));
    assert_eq!(versions(&slot, id, vcx).len(), 2);
    assert!(present(vcx, "theme-editor-unsaved"));

    pick(vcx, "button-Restore entire Theme");
    wait_dialog(&shell, vcx, SAVE_GUARD);
    pick(vcx, "button-Discard changes");
    wait_versions(vcx, &slot, id, 3);
    assert_eq!(
        stored(&slot, id, vcx).theme.settings(),
        first.theme.settings()
    );
    wait(vcx, |cx| staged(&shell, cx) == *first.theme.settings());

    // The current version is the first one again, so the save in the middle is
    // the one to restore.
    pick(vcx, "theme-responses-garamond");
    let unsaved = staged(&shell, vcx);
    compare_row(vcx, 3, 1);
    restore_it(vcx);
    wait_dialog(&shell, vcx, SAVE_GUARD);
    pick(vcx, "button-Save changes");
    wait_versions(vcx, &slot, id, 5);
    wait(vcx, |cx| {
        let said = toasts(&shell, cx);
        said.iter().any(|toast| toast.starts_with("Restored the"))
    });
    settle(vcx);
    let said = toasts(&shell, vcx);
    assert!(
        !said
            .iter()
            .any(|toast| toast.starts_with("Parish Dark saved")),
        "the save's Undo is dead"
    );
    assert_eq!(settings_at(&slot, id, 3, vcx), unsaved, "saved first");
    let lightened = settings_at(&slot, id, 1, vcx);
    assert_eq!(stored(&slot, id, vcx).theme.settings(), &lightened);
    wait(vcx, |cx| staged(&shell, cx) == lightened);
    assert!(!present(vcx, "theme-editor-unsaved"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_version_like_the_current_one_offers_no_restore(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-same");
    let id = edit_new(&shell, vcx);
    lighten_lyrics(vcx);
    save(&shell, &slot, id, vcx);
    compare_creation(vcx, 2);
    restore_it(vcx);
    wait_versions(vcx, &slot, id, 3);

    compare_creation(vcx, 3);
    assert!(!present(vcx, "button-Restore this version"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_shared_theme_is_asked_about_as_a_save_is_and_a_later_change_refuses(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-shared");
    let id = create(&shell, "Parish Dark", vcx);
    plan(&slot, 3, Some(id), vcx);
    plan(&slot, 10, Some(id), vcx);
    pick(vcx, "theme-open-Parish Dark");
    lighten_lyrics(vcx);
    press(vcx, "ctrl-s");
    wait(vcx, |cx| dialog(&shell, cx).is_some());
    pick(vcx, "button-Save for 2 plans");
    wait_versions(vcx, &slot, id, 2);

    compare_creation(vcx, 2);
    pick(vcx, "button-Restore this version");
    assert!(present(vcx, "button-Save for 2 plans"));
    // Saved elsewhere while the question is open.
    let held = stored(&slot, id, vcx);
    let settings = ordo_black()
        .settings()
        .with_group(TextGroup::Lyrics, domain::themes::GroupChange::Weight(700));
    let settings = settings.expect("weight");
    let write = slot
        .with(|storage| storage.save_theme(id, settings, None, held.theme.revision()))
        .expect("open");
    vcx.foreground_executor().block_test(write).expect("saved");
    pick(vcx, "button-Save for 2 plans");
    wait_shown(vcx, "two-stage-refusal");
    assert_eq!(versions(&slot, id, vcx).len(), 3);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_version_whose_picture_is_gone_shows_the_fallback_and_says_so(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let record = pictured_record();
    let fake = Rc::new(Fake::default());
    fake.themes.borrow_mut().push(record.clone());
    let (_shell, vcx) = over(cx, fake.clone());
    let name = record.theme.name().to_owned();

    choose(vcx, &name, 4);
    wait_shown(vcx, "history-failed");
    press(vcx, "escape");
    settle(vcx);

    let later = Theme::new(
        record.theme.id(),
        &name,
        ordo_black().settings().clone(),
        RevisionId::from_entity(entity(104)),
    )
    .expect("theme");
    *fake.revisions.borrow_mut() = vec![
        version(record.theme.clone(), RevisionKind::Creation),
        version(later, RevisionKind::Edit),
    ];
    choose(vcx, &name, 4);
    wait_shown(vcx, "history-session-1");
    pick(vcx, "history-session-1");
    pick(vcx, "history-revision-1-0");
    wait_shown(vcx, "theme-history-version-fallback");
    assert!(!present(vcx, "theme-history-current-fallback"));
}

#[gpui::test]
fn history_works_by_keyboard_on_1366_by_768_at_200_percent(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-keys");
    let id = edit_new(&shell, vcx);
    lighten_lyrics(vcx);
    save(&shell, &slot, id, vcx);
    pick(vcx, "theme-editor-back");
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    for _ in 0..40 {
        if focused(&shell, Some(id), vcx) {
            break;
        }
        press(vcx, "tab");
    }
    // The card's View or Edit button, then its menu.
    press(vcx, "tab tab enter");
    settle(vcx);
    press(vcx, "end enter");
    wait_shown(vcx, "history-session-1");
    press(vcx, "end right down enter");
    wait_shown(vcx, "theme-change-0");
    let change = vcx.debug_bounds("theme-change-0").expect("drawn");
    assert!(change.left() >= px(0.0) && change.right() <= px(1366.0));
    press(vcx, "escape");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("History"));
    press(vcx, "escape");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx), None);
    close(vcx, &slot, &dir);
}

/// A saved state of `theme` as History lists it.
fn version(theme: Theme, kind: RevisionKind) -> ThemeHistoryEntry {
    let revision = ThemeRevision {
        theme,
        parent: None,
        kind,
        restored_from: None,
        created_at: at(),
    };
    ThemeHistoryEntry {
        id: revision.theme.revision(),
        created_at: Some(at()),
        revision: Ok(revision),
    }
}

/// Themes in memory with one whose History has two versions that differ, and
/// its name.
fn versioned() -> (Rc<Fake>, String) {
    let fake = Rc::new(Fake::default());
    let head = plain_record(5);
    let name = head.theme.name().to_owned();
    let first = Theme::new(
        head.theme.id(),
        &name,
        ordo_black().settings().clone(),
        RevisionId::from_entity(entity(104)),
    )
    .expect("theme");
    *fake.revisions.borrow_mut() = vec![
        version(first, RevisionKind::Creation),
        version(head.theme.clone(), RevisionKind::Edit),
    ];
    fake.themes.borrow_mut().push(head);
    (fake, name)
}

/// Opens History from the card named `name` and compares the older version.
fn compare_from_card(cx: &mut VisualTestContext, name: &str) {
    choose(cx, name, 4);
    wait_shown(cx, "history-session-1");
    pick(cx, "history-session-1");
    pick(cx, "history-revision-1-0");
    wait_shown(cx, "theme-change-0");
}

/// An interrupted presentation is recovered over whatever is open.
fn recover(shell: &Entity<ShellView>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        shell.finish_startup_recovery(interrupted_session(), window, cx);
    });
    settle(cx);
}

fn space_advances(shell: &Entity<ShellView>, cx: &mut VisualTestContext) {
    let presenter = shell.read_with(cx, |shell, _| {
        shell.presenter().expect("presenting").clone()
    });
    cx.simulate_keystrokes("space");
    settle(cx);
    let live = presenter.read_with(cx, |view, _| view.engine().state().live());
    assert_eq!(live, LiveState::Live);
}

#[gpui::test]
fn a_history_read_answered_under_the_presenter_leaves_it_the_keys(cx: &mut TestAppContext) {
    let (fake, name) = versioned();
    let (shell, vcx) = over(cx, fake.clone());
    use_projector(&shell, vcx);
    let open = hold(&fake.hold_history);
    choose(vcx, &name, 4);
    recover(&shell, vcx);
    drop(open);
    settle(vcx);
    space_advances(&shell, vcx);
}

#[gpui::test]
fn a_restore_finished_under_the_presenter_leaves_it_the_keys(cx: &mut TestAppContext) {
    let (fake, name) = versioned();
    let (shell, vcx) = over(cx, fake.clone());
    use_projector(&shell, vcx);
    compare_from_card(vcx, &name);
    let open = hold(&fake.hold_writes);
    restore_it(vcx);
    assert_eq!(fake.restores.get(), 1);
    recover(&shell, vcx);
    drop(open);
    settle(vcx);
    space_advances(&shell, vcx);
}

/// Confirms a restore that first saves the editor's changes, does `meanwhile`
/// while that save is held, and checks that no restore was made.
fn restore_during_a_save(
    cx: &mut TestAppContext,
    meanwhile: fn(&Entity<ShellView>, &mut VisualTestContext),
) {
    let (fake, name) = versioned();
    let (shell, vcx) = over(cx, fake.clone());
    pick(vcx, &format!("theme-open-{name}"));
    lighten_lyrics(vcx);
    compare_creation(vcx, 2);
    restore_it(vcx);
    wait_dialog(&shell, vcx, SAVE_GUARD);
    let open = hold(&fake.hold_writes);
    pick(vcx, "button-Save changes");
    meanwhile(&shell, vcx);
    drop(open);
    settle(vcx);
    assert_eq!(fake.restores.get(), 0);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Compare version"));
}

#[gpui::test]
fn a_restore_taken_back_with_escape_during_the_save_is_not_made(cx: &mut TestAppContext) {
    restore_during_a_save(cx, |shell, cx| {
        press(cx, "escape");
        settle(cx);
        assert_eq!(dialog(shell, cx).as_deref(), Some("Compare version"));
        assert!(!present(cx, "two-stage-message"));
        // Asking again is not confirming again.
        pick(cx, "button-Restore this version");
    });
}

#[gpui::test]
fn a_restore_whose_comparison_was_closed_during_the_save_is_not_made(cx: &mut TestAppContext) {
    restore_during_a_save(cx, |shell, cx| {
        // The first Escape leaves the question, the second the comparison.
        press(cx, "escape");
        press(cx, "escape");
        settle(cx);
        assert_ne!(dialog(shell, cx).as_deref(), Some("Compare version"));
        pick(cx, "history-revision-1-0");
        wait_shown(cx, "theme-change-0");
    });
}

#[gpui::test]
fn plans_counted_since_the_question_was_worded_stop_the_restore(cx: &mut TestAppContext) {
    let (fake, name) = versioned();
    let (_shell, vcx) = over(cx, fake.clone());
    compare_from_card(vcx, &name);
    pick(vcx, "button-Restore this version");
    fake.plans.set(3);
    pick(vcx, "button-Restore entire Theme");
    wait_shown(vcx, "two-stage-refusal");
    assert_eq!(fake.restores.get(), 0);
}

#[gpui::test]
fn a_damaged_theme_is_recovered_from_its_history(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    *fake.damaged.borrow_mut() = vec![damaged(7, false)];
    let sound = Theme::new(
        ThemeId::from_entity(entity(7)),
        "Parish",
        ordo_black().settings().clone(),
        RevisionId::from_entity(entity(104)),
    )
    .expect("theme");
    let head = RevisionId::from_entity(entity(105));
    *fake.revisions.borrow_mut() = vec![
        version(sound, RevisionKind::Creation),
        ThemeHistoryEntry {
            id: head,
            created_at: Some(at()),
            revision: Err(StorageError::RevisionIntegrity { id: head }),
        },
    ];
    let (shell, vcx) = over(cx, fake.clone());
    compare_from_card_of_damaged(vcx);
    restore_it(vcx);
    wait(vcx, |cx| names(&shell, cx) == ["Parish"]);
    assert_eq!(fake.restores.get(), 1);
}

/// The damaged card's menu has **Archive** and then **History**.
fn compare_from_card_of_damaged(cx: &mut VisualTestContext) {
    choose(cx, DAMAGED, 1);
    wait_shown(cx, "history-session-1");
    pick(cx, "history-session-1");
    pick(cx, "history-revision-1-0");
    wait_shown(cx, "theme-change-0");
}

#[gpui::test]
fn two_versions_over_one_picture_read_it_once(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let record = pictured_record();
    let name = record.theme.name().to_owned();
    let renamed = Theme::new(
        record.theme.id(),
        "Renamed",
        record.theme.settings().clone(),
        RevisionId::from_entity(entity(104)),
    )
    .expect("theme");
    let fake = Rc::new(Fake::default());
    *fake.revisions.borrow_mut() = vec![
        version(renamed, RevisionKind::Creation),
        version(record.theme.clone(), RevisionKind::Edit),
    ];
    fake.themes.borrow_mut().push(record);
    let (_shell, vcx) = over(cx, fake.clone());
    choose(vcx, &name, 4);
    wait_shown(vcx, "history-session-1");
    pick(vcx, "history-session-1");
    let before = fake.pictures_asked.get();
    pick(vcx, "history-revision-1-0");
    wait_shown(vcx, "theme-history-version-fallback");
    wait_shown(vcx, "theme-history-current-fallback");
    assert_eq!(fake.pictures_asked.get(), before + 1);
}

#[gpui::test]
fn changes_a_refused_restore_was_to_discard_are_kept(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-discard");
    let id = edit_new(&shell, vcx);
    lighten_lyrics(vcx);
    save(&shell, &slot, id, vcx);
    pick(vcx, "theme-responses-garamond");
    let unsaved = staged(&shell, vcx);
    compare_creation(vcx, 2);
    pick(vcx, "button-Restore this version");
    // Saved elsewhere while the question is open.
    let held = stored(&slot, id, vcx);
    let settings = ordo_black()
        .settings()
        .with_group(TextGroup::Lyrics, GroupChange::Weight(700))
        .expect("weight");
    let write = slot
        .with(|storage| storage.save_theme(id, settings, None, held.theme.revision()))
        .expect("open");
    vcx.foreground_executor().block_test(write).expect("saved");
    pick(vcx, "button-Restore entire Theme");
    wait_dialog(&shell, vcx, SAVE_GUARD);
    pick(vcx, "button-Discard changes");
    wait_shown(vcx, "two-stage-refusal");
    assert_eq!(staged(&shell, vcx), unsaved);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_save_that_already_gave_the_chosen_version_is_not_restored_again(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-already");
    let id = edit_new(&shell, vcx);
    let first = stored(&slot, id, vcx);
    let weight = first.theme.settings().group(TextGroup::Lyrics).weight;
    lighten_lyrics(vcx);
    save(&shell, &slot, id, vcx);
    pick(vcx, &format!("theme-lyrics-weight-{weight}"));
    compare_creation(vcx, 2);
    restore_it(vcx);
    wait_dialog(&shell, vcx, SAVE_GUARD);
    pick(vcx, "button-Save changes");
    wait_shown(vcx, "two-stage-refusal");
    assert_eq!(versions(&slot, id, vcx).len(), 3);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_conflict_ends_when_the_saved_settings_come_back(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-conflict");
    let id = edit_new(&shell, vcx);
    let first = stored(&slot, id, vcx);
    let created = first.theme.revision();
    pick(vcx, "theme-responses-garamond");
    let open = editor(&shell, vcx);
    let store = library(&shell, vcx).read_with(vcx, |library, _| library.store().clone());

    let other = first
        .theme
        .settings()
        .with_group(TextGroup::Lyrics, GroupChange::Weight(400))
        .expect("weight");
    let save = ThemeWrite::Save(id, Box::new(other), None, created);
    vcx.update(|_, cx| store.update(cx, |store, cx| store.write(save, cx)))
        .detach();
    wait(vcx, |cx| {
        open.read_with(cx, |editor, _| editor.is_conflicted())
    });

    let head = stored(&slot, id, vcx).theme.revision();
    let undo = ThemeWrite::Restore(created, head);
    vcx.update(|_, cx| store.update(cx, |store, cx| store.write(undo, cx)))
        .detach();
    wait(vcx, |cx| {
        !open.read_with(cx, |editor, _| editor.is_conflicted())
    });
    close(vcx, &slot, &dir);
}
