//! Theme History, restoring a version, and the task's end to end run through
//! the page, over a real parish store.

use domain::{
    revisions::RevisionKind,
    themes::{Alignment, TextGroup, ThemeSettings, ordo_black},
};
use storage::{ThemeHistoryEntry, ThemeRevision};

use super::{
    appearance::{close_pop_up, offer, tall_png, type_code, wait_picture, with_picker},
    editor::plan,
    *,
};
use crate::themes::editor::ThemeEditor;

const SAVE_GUARD: &str = "Save changes to Parish Dark?";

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

/// One change to what is staged.
fn lighten_lyrics(cx: &mut VisualTestContext) {
    pick(cx, "theme-lyrics-weight-400");
}

fn save(shell: &Entity<ShellView>, slot: &StorageSlot, id: ThemeId, cx: &mut VisualTestContext) {
    let len = versions(slot, id, cx).len() + 1;
    press(cx, "ctrl-s");
    wait_versions(cx, slot, id, len);
    let toast = |cx: &mut VisualTestContext| !toasts(shell, cx).is_empty();
    wait(cx, toast);
    settle(cx);
}

/// Opens History from the editor and compares the first version of all, which
/// is the last row.
fn compare_creation(cx: &mut VisualTestContext, rows: usize) {
    pick(cx, "theme-editor-history");
    let session: &'static str = format!("history-session-{}", rows - 1).leak();
    wait_shown(cx, session);
    pick(cx, session);
    pick(cx, &format!("history-revision-{}-0", rows - 1));
    wait_shown(cx, "theme-change-0");
}

fn restore_it(cx: &mut VisualTestContext) {
    pick(cx, "button-Restore this version");
    assert!(present(cx, "two-stage-message"));
    pick(cx, "button-Restore entire Theme");
}

#[gpui::test]
fn a_copy_of_ordo_black_is_changed_saved_and_put_back_from_history(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-e2e");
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
        pick(vcx, &format!("theme-sample-{at}"));
        wait(vcx, |cx| {
            open.read_with(cx, |editor, cx| editor.frame(cx).is_some())
        });
    }
    let changed = staged(&shell, vcx);
    assert_eq!(changed.layout().alignment, Alignment::Left);
    save(&shell, &slot, id, vcx);
    assert_eq!(stored(&slot, id, vcx).theme.settings(), &changed);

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
    let kind = last.revision.expect("readable").kind;
    assert_eq!(kind, RevisionKind::Restoration);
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
    assert_eq!(dialog(&shell, vcx).as_deref(), Some(SAVE_GUARD));
    pick(vcx, "button-Keep editing");
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Compare version"));
    assert_eq!(versions(&slot, id, vcx).len(), 2);
    assert!(present(vcx, "theme-editor-unsaved"));

    pick(vcx, "button-Restore entire Theme");
    pick(vcx, "button-Discard changes");
    wait_versions(vcx, &slot, id, 3);
    assert_eq!(
        stored(&slot, id, vcx).theme.settings(),
        first.theme.settings()
    );
    wait(vcx, |cx| staged(&shell, cx) == *first.theme.settings());

    lighten_lyrics(vcx);
    let lightened = staged(&shell, vcx);
    compare_creation(vcx, 3);
    restore_it(vcx);
    pick(vcx, "button-Save changes");
    wait_versions(vcx, &slot, id, 5);
    assert_eq!(settings_at(&slot, id, 3, vcx), lightened, "saved first");
    assert_eq!(
        stored(&slot, id, vcx).theme.settings(),
        first.theme.settings()
    );
    wait(vcx, |cx| staged(&shell, cx) == *first.theme.settings());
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

    let version = |theme: Theme, kind| {
        let revision = ThemeRevision {
            theme,
            parent: None,
            kind,
            restored_from: None,
            created_at: record.created_at,
        };
        ThemeHistoryEntry {
            id: revision.theme.revision(),
            created_at: Some(record.created_at),
            revision: Ok(revision),
        }
    };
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
