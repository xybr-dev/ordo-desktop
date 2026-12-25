//! Damage, unreadable lists, and writes that fail, are stale or still run.

use super::*;

const BUSY: &str = "Couldn't save. Ordo is still saving the last change.";
const UNWRITTEN: &str = "The change couldn\u{2019}t be written to the parish database.";

fn pair() -> Vec<MassTemplateDraft> {
    vec![draft("Misa", "Cebuano"), draft("Other", "Cebuano")]
}

#[gpui::test]
fn a_damaged_template_is_a_row_that_archives_and_restores_and_hides_no_other(
    cx: &mut TestAppContext,
) {
    let fake = Fake::with(pair());
    *fake.damaged.borrow_mut() = vec![damaged(7, true)];
    let (shell, vcx) = over(cx, fake.clone());
    assert_eq!(names(&shell, vcx), ["Misa", "Other", DAMAGED]);
    let broken = row(&shell, DAMAGED, vcx);
    assert!(broken.damaged);
    assert_eq!(broken.menu.len(), 3);
    assert_eq!(broken.menu[1].0, RowAction::Archive);
    choose(vcx, DAMAGED, 1);
    wait_toast(
        &shell,
        "Archived the template that can\u{2019}t be read. New Celebrations won\u{2019}t \
         offer it. Its language has no fallback until another is chosen.",
        vcx,
    );
    assert_eq!(names(&shell, vcx), ["Misa", "Other"]);
    click(vcx, "templates-show-archived");
    settle(vcx);
    assert_eq!(row(&shell, DAMAGED, vcx).menu[1].0, RowAction::Restore);
    choose(vcx, DAMAGED, 1);
    wait_toast(
        &shell,
        "Restored the template that can\u{2019}t be read.",
        vcx,
    );
}

#[gpui::test]
fn a_list_that_cannot_be_read_or_rebuilt_can_be_tried_again(cx: &mut TestAppContext) {
    let fake = Fake::with(pair());
    fake.fail_reads.set(true);
    let (shell, vcx) = over(cx, fake.clone());
    assert!(present(vcx, "templates-unavailable"));
    fake.fail_reads.set(false);
    fake.listed_twice.set(true);
    click(vcx, "button-Try again");
    settle(vcx);
    assert!(present(vcx, "templates-unavailable"), "refused as a whole");
    assert!(rows(&shell, vcx).is_empty());
    fake.listed_twice.set(false);
    click(vcx, "button-Try again");
    settle(vcx);
    assert_eq!(names(&shell, vcx), ["Misa", "Other"]);
}

#[gpui::test]
fn only_one_write_runs_at_a_time(cx: &mut TestAppContext) {
    let fake = Fake::with(pair());
    let (shell, vcx) = over(cx, fake.clone());
    let gate = fake.hold();
    choose(vcx, "Other", 2);
    choose(vcx, "Other", 3);
    wait_toast(&shell, BUSY, vcx);
    drop(gate);
    wait_toast(
        &shell,
        "Other is the Cebuano fallback. Misa no longer is.",
        vcx,
    );
    assert_eq!(names(&shell, vcx), ["Misa", "Other"]);
}

#[gpui::test]
fn a_failed_write_says_so_and_keeps_what_was_typed(cx: &mut TestAppContext) {
    let fake = Fake::with(pair());
    fake.fail_writes.set(true);
    let (shell, vcx) = over(cx, fake.clone());
    let failure = format!("Couldn't save. {UNWRITTEN}");
    click(vcx, "templates-new");
    settle(vcx);
    name_it(vcx, "Feast");
    wait_toast(&shell, &failure, vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("New template"));
    assert_eq!(refused(&shell, vcx), None);
    let typed = library(&shell, vcx).read_with(vcx, |library, cx| {
        library.naming().expect("dialog").read(cx).name(cx)
    });
    assert_eq!(typed, "Feast");
    press(vcx, "escape");
    settle(vcx);
    shell.update(vcx, |shell, cx| {
        shell.overlays().dismiss_toast(failure.clone(), cx)
    });
    settle(vcx);
    choose(vcx, "Other", 3);
    wait_toast(&shell, &failure, vcx);
    assert_eq!(names(&shell, vcx), ["Misa", "Other"]);
    assert!(
        toasts(&shell, vcx)
            .iter()
            .all(|t| !t.starts_with("Archived"))
    );
}

#[gpui::test]
fn an_archive_that_fails_or_is_refused_keeps_focus_on_its_row(cx: &mut TestAppContext) {
    let mut drafts = pair();
    drafts.push(draft("Third", "Cebuano"));
    let fake = Fake::with(drafts);
    let other = fake.id("Other");
    let (shell, vcx) = over(cx, fake.clone());
    fake.fail_writes.set(true);
    choose(vcx, "Other", 3);
    wait_toast(&shell, &format!("Couldn't save. {UNWRITTEN}"), vcx);
    assert!(focused(&shell, Some(other), vcx), "after a failure");
    fake.fail_writes.set(false);
    let gate = fake.hold();
    choose(vcx, "Third", 2);
    choose(vcx, "Other", 3);
    wait_toast(&shell, BUSY, vcx);
    assert!(focused(&shell, Some(other), vcx), "after a refusal");
    drop(gate);
}

#[gpui::test]
fn undoing_the_archive_of_a_damaged_fallback_says_it_lost_the_role(cx: &mut TestAppContext) {
    let fake = Fake::with(pair());
    *fake.damaged.borrow_mut() = vec![damaged(7, true)];
    let (shell, vcx) = over(cx, fake.clone());
    choose(vcx, DAMAGED, 1);
    settle(vcx);
    click(vcx, "button-Undo");
    wait_toast(
        &shell,
        "Restored the template that can\u{2019}t be read. It is no longer its language\u{2019}s fallback.",
        vcx,
    );
}

#[gpui::test]
fn a_damaged_previous_fallback_is_named_at_the_start_of_a_sentence(cx: &mut TestAppContext) {
    let fake = Fake::with(pair());
    fake.previous.set(Some(damaged(7, true).id));
    let (shell, vcx) = over(cx, fake.clone());
    choose(vcx, "Other", 2);
    wait_toast(
        &shell,
        "Other is the Cebuano fallback. The template that can\u{2019}t be read no longer is.",
        vcx,
    );
}

#[gpui::test]
fn closing_the_dialog_does_not_lose_what_the_save_did(cx: &mut TestAppContext) {
    let fake = Fake::with(pair());
    let (shell, vcx) = over(cx, fake.clone());
    let cases = [
        (false, "Feast", "Created Feast.".to_owned()),
        (
            true,
            "Fiesta",
            format!("Couldn't create Fiesta. {UNWRITTEN}"),
        ),
    ];
    for (fails, name, told) in cases {
        fake.fail_writes.set(fails);
        let gate = fake.hold();
        click(vcx, "templates-new");
        settle(vcx);
        name_it(vcx, name);
        press(vcx, "escape");
        settle(vcx);
        assert_eq!(dialog(&shell, vcx), None);
        assert!(toasts(&shell, vcx).iter().all(|t| *t != told));
        drop(gate);
        wait_toast(&shell, &told, vcx);
    }
}

#[gpui::test]
fn a_finished_write_waits_for_the_open_dialog_before_it_moves_focus(cx: &mut TestAppContext) {
    let fake = Fake::with(pair());
    let other = fake.id("Other");
    let (shell, vcx) = over(cx, fake.clone());
    let gate = fake.hold();
    choose(vcx, "Other", 2);
    click(vcx, "templates-new");
    settle(vcx);
    drop(gate);
    wait_toast(
        &shell,
        "Other is the Cebuano fallback. Misa no longer is.",
        vcx,
    );
    assert!(!focused(&shell, Some(other), vcx));
    let typing = library(&shell, vcx).read_with(vcx, |library, cx| {
        library.naming().expect("dialog").read(cx).name(cx)
    });
    vcx.simulate_input("x");
    settle(vcx);
    let after = library(&shell, vcx).read_with(vcx, |library, cx| {
        library.naming().expect("dialog").read(cx).name(cx)
    });
    assert_eq!(after, format!("{typing}x"), "the name field kept the keys");
}

#[gpui::test]
fn a_name_taken_since_the_dialog_read_is_refused_and_then_shown(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "templates-stale", pair());
    click(vcx, "templates-new");
    settle(vcx);
    let made = slot
        .with(|storage| storage.create_mass_template(draft("Feast", "Cebuano")))
        .expect("open");
    vcx.foreground_executor().block_test(made).expect("created");
    name_it(vcx, "Feast");
    wait_toast(
        &shell,
        "Couldn't save. Another template already has that name.",
        vcx,
    );
    assert_eq!(
        refused(&shell, vcx).as_deref(),
        Some("That name is already used.")
    );
    close(vcx, &slot, &dir);
}

/// The reason under a dialog's buttons keeps its line, or the buttons move.
#[gpui::test]
fn every_refusal_in_the_naming_dialog_takes_one_line(cx: &mut TestAppContext) {
    let fake = Fake::with(pair());
    let (shell, vcx) = over(cx, fake.clone());
    let line = |vcx: &mut VisualTestContext| {
        let reason = vcx.debug_bounds("control-unavailable").expect("a reason");
        reason.size.height
    };
    click(vcx, "templates-new");
    settle(vcx);
    let blank = line(vcx);

    vcx.simulate_input("Misa");
    settle(vcx);
    assert_eq!(
        refused(&shell, vcx).as_deref(),
        Some("That name is already used.")
    );
    assert_eq!(line(vcx), blank);
    press(vcx, "escape");
    settle(vcx);

    choose(vcx, "Misa", 1);
    *fake.library.borrow_mut() = MassTemplates::new();
    let store = library(&shell, vcx).read_with(vcx, |library, _| library.store().clone());
    store.update(vcx, |store, cx| store.reload(cx));
    settle(vcx);
    assert_eq!(
        refused(&shell, vcx).as_deref(),
        Some("The source template can\u{2019}t be read.")
    );
    assert_eq!(line(vcx), blank);
}
