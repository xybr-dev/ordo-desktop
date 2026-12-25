//! Changing the fallback, archiving, Undo and the keyboard.

use super::*;

const ARCHIVED: &str = "New Celebrations won\u{2019}t offer it.";

/// Misa, the Cebuano fallback, and Other beside it.
fn pair() -> Vec<MassTemplateDraft> {
    vec![draft("Misa", "Cebuano"), draft("Other", "Cebuano")]
}

#[gpui::test]
fn choosing_a_fallback_names_who_lost_the_role_and_can_be_undone(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-fallback", pair());
    choose(vcx, "Other", 2);
    wait_toast(
        &shell,
        "Other is the Cebuano fallback. Misa no longer is.",
        vcx,
    );
    assert!(is_fallback(&shell, "Other", vcx));
    assert!(!is_fallback(&shell, "Misa", vcx));
    click(vcx, "button-Undo");
    wait_toast(
        &shell,
        "Misa is the Cebuano fallback. Other no longer is.",
        vcx,
    );
    assert!(is_fallback(&shell, "Misa", vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_first_fallback_of_a_language_offers_no_undo(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-no-holder", pair());
    archive_fallback(&shell, "Misa", vcx);
    vcx.executor().advance_clock(Duration::from_secs(60));
    settle(vcx);
    choose(vcx, "Other", 2);
    wait_toast(&shell, "Other is the Cebuano fallback.", vcx);
    assert!(!present(vcx, "button-Undo"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn archiving_runs_at_once_and_can_be_undone(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-archive", pair());
    let other = stored(&shell, "Other", vcx).id();
    let misa = stored(&shell, "Misa", vcx).id();
    choose(vcx, "Other", 3);
    wait_toast(&shell, &format!("Archived Other. {ARCHIVED}"), vcx);
    assert_eq!(names(&shell, vcx), ["Misa"]);
    assert!(focused(&shell, Some(misa), vcx));
    click(vcx, "button-Undo");
    wait_toast(&shell, "Restored Other.", vcx);
    assert_eq!(names(&shell, vcx), ["Misa", "Other"]);
    assert!(focused(&shell, Some(other), vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn archiving_the_fallback_says_so_and_undo_gives_the_role_back(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-archive-fallback", pair());
    choose(vcx, "Misa", 3);
    let told =
        format!("Archived Misa. {ARCHIVED} Cebuano has no fallback until another is chosen.");
    wait_toast(&shell, &told, vcx);
    assert!(!is_fallback(&shell, "Other", vcx));
    click(vcx, "button-Undo");
    wait_toast(
        &shell,
        "Restored Misa. It is the Cebuano fallback again.",
        vcx,
    );
    assert!(is_fallback(&shell, "Misa", vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn restoring_a_former_fallback_says_the_language_still_has_none(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-restore-no-fallback", pair());
    choose(vcx, "Misa", 3);
    let archived =
        format!("Archived Misa. {ARCHIVED} Cebuano has no fallback until another is chosen.");
    wait_toast(&shell, &archived, vcx);
    dismiss(&shell, &archived, vcx);
    click(vcx, "templates-show-archived");
    settle(vcx);

    choose(vcx, "Misa", 2);

    wait_toast(
        &shell,
        "Restored Misa. Cebuano has no fallback until another is chosen.",
        vcx,
    );
    assert!(!is_fallback(&shell, "Misa", vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn an_undo_that_only_half_works_says_what_state_is_left(cx: &mut TestAppContext) {
    let fake = Fake::with(pair());
    let (shell, vcx) = over(cx, fake.clone());
    choose(vcx, "Misa", 3);
    settle(vcx);
    fake.fail_fallback.set(true);
    click(vcx, "button-Undo");
    wait_toast(
        &shell,
        "Restored Misa, but couldn't make it the Cebuano fallback again. Cebuano has no \
         fallback. The change couldn\u{2019}t be written to the parish database.",
        vcx,
    );
    assert_eq!(names(&shell, vcx), ["Misa", "Other"]);
    assert!(!is_fallback(&shell, "Misa", vcx));
}

fn trio() -> Vec<MassTemplateDraft> {
    let mut drafts = pair();
    drafts.push(draft("Third", "Cebuano"));
    drafts
}

/// Takes the toast saying `text` away, leaving the Undo of an older one.
fn dismiss(shell: &Entity<ShellView>, text: &str, cx: &mut VisualTestContext) {
    let text = text.to_owned();
    shell.update(cx, |shell, cx| shell.overlays().dismiss_toast(text, cx));
    settle(cx);
}

#[gpui::test]
fn undoing_an_archive_leaves_the_role_with_a_newer_choice(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-archive-newer", pair());
    archive_fallback(&shell, "Misa", vcx);
    choose(vcx, "Other", 2);
    wait_toast(&shell, "Other is the Cebuano fallback.", vcx);
    click(vcx, "button-Undo");
    wait_toast(
        &shell,
        "Restored Misa. Other stays the Cebuano fallback.",
        vcx,
    );
    assert!(is_fallback(&shell, "Other", vcx));
    assert!(!is_fallback(&shell, "Misa", vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn undoing_a_fallback_change_does_nothing_once_the_role_has_moved_on(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-fallback-newer", trio());
    choose(vcx, "Other", 2);
    wait_toast(
        &shell,
        "Other is the Cebuano fallback. Misa no longer is.",
        vcx,
    );
    choose(vcx, "Third", 2);
    let newer = "Third is the Cebuano fallback. Other no longer is.";
    wait_toast(&shell, newer, vcx);
    dismiss(&shell, newer, vcx);
    click(vcx, "button-Undo");
    wait_toast(
        &shell,
        "Nothing was undone. Third is the Cebuano fallback now.",
        vcx,
    );
    assert!(is_fallback(&shell, "Third", vcx));
    assert!(!is_fallback(&shell, "Misa", vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn undoing_a_restore_says_when_it_leaves_the_language_without_a_fallback(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-restore-undo", pair());
    choose(vcx, "Other", 3);
    wait_toast(&shell, &format!("Archived Other. {ARCHIVED}"), vcx);
    click(vcx, "templates-show-archived");
    settle(vcx);
    dismiss(&shell, &format!("Archived Other. {ARCHIVED}"), vcx);
    choose(vcx, "Other", 2);
    wait_toast(&shell, "Restored Other.", vcx);
    choose(vcx, "Other", 2);
    let chosen = "Other is the Cebuano fallback. Misa no longer is.";
    wait_toast(&shell, chosen, vcx);
    dismiss(&shell, chosen, vcx);
    click(vcx, "button-Undo");
    wait_toast(
        &shell,
        &format!("Archived Other. {ARCHIVED} Cebuano has no fallback until another is chosen."),
        vcx,
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn create_duplicate_fallback_and_archive_work_by_keyboard(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-keyboard", vec![draft("Misa", "Cebuano")]);
    let tab_to = |vcx: &mut VisualTestContext, id| {
        for _ in 0..40 {
            if focused(&shell, id, vcx) {
                return;
            }
            press(vcx, "tab");
        }
        panic!("never reached by Tab");
    };
    // Create.
    tab_to(vcx, None);
    press(vcx, "enter");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("New template"));
    name_it(vcx, "Keys");
    wait_toast(&shell, "Created Keys.", vcx);
    let keys = stored(&shell, "Keys", vcx).id();
    assert!(focused(&shell, Some(keys), vcx));
    // Edit and then the menu follow their row. Duplicate is the second action.
    press(vcx, "tab tab enter");
    settle(vcx);
    press(vcx, "down enter");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Duplicate Keys"));
    press(vcx, "enter");
    wait_toast(&shell, "Created Keys copy.", vcx);
    let copy = stored(&shell, "Keys copy", vcx).id();
    assert!(focused(&shell, Some(copy), vcx));
    // Fallback.
    press(vcx, "tab tab enter");
    settle(vcx);
    press(vcx, "down down enter");
    wait_toast(
        &shell,
        "Keys copy is the Cebuano fallback. Misa no longer is.",
        vcx,
    );
    assert!(focused(&shell, Some(copy), vcx));
    // Archive, which the fallback reaches past its disabled row.
    press(vcx, "tab tab enter");
    settle(vcx);
    press(vcx, "down down enter");
    wait_toast(
        &shell,
        &format!("Archived Keys copy. {ARCHIVED} Cebuano has no fallback until another is chosen."),
        vcx,
    );
    assert_eq!(names(&shell, vcx), ["Keys", "Misa"]);
    let misa = stored(&shell, "Misa", vcx).id();
    assert!(
        focused(&shell, Some(misa), vcx),
        "the row that took its place"
    );
    close(vcx, &slot, &dir);
}
