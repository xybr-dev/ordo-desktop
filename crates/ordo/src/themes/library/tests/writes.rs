//! Writes that fail, are stale or are still running.

use super::*;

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

    // The create left the same words up.
    shell.update(vcx, |shell, cx| shell.overlays().dismiss_toast(failure, cx));
    settle(vcx);
    assert!(toasts(&shell, vcx).iter().all(|t| t != failure));
    choose(vcx, "Parish", 3);
    wait_toast(&shell, failure, vcx);
    assert_eq!(names(&shell, vcx), ["Parish"]);
    assert!(
        toasts(&shell, vcx)
            .iter()
            .all(|t| !t.starts_with("Archived"))
    );
}

#[gpui::test]
fn closing_the_naming_dialog_does_not_lose_what_the_save_did(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    let gate = hold(&fake.hold_writes);
    let (shell, vcx) = over(cx, fake.clone());
    let cases = [
        (false, "Created Feast."),
        (
            true,
            "Couldn't create Feast. The change couldn\u{2019}t be written to the parish database.",
        ),
    ];
    drop(gate);
    for (fails, told) in cases {
        fake.fail_writes.set(fails);
        let gate = hold(&fake.hold_writes);
        click(vcx, "themes-create");
        settle(vcx);
        name_it(vcx, "Feast");
        press(vcx, "escape");
        settle(vcx);
        assert_eq!(dialog(&shell, vcx), None);
        assert!(toasts(&shell, vcx).iter().all(|t| t != told));
        drop(gate);
        wait_toast(&shell, told, vcx);
    }
}

#[gpui::test]
fn a_finished_write_waits_for_the_open_dialog_before_it_moves_focus(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    let held = plain_record(3);
    let id = held.theme.id();
    *fake.themes.borrow_mut() = vec![held];
    let (shell, vcx) = over(cx, fake.clone());
    let gate = hold(&fake.hold_writes);
    choose(vcx, "Parish", 2);
    click(vcx, "themes-create");
    settle(vcx);
    drop(gate);
    wait_toast(
        &shell,
        "Parish is the parish default for new Mass plans.",
        vcx,
    );
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Create parish theme"));
    assert!(!focused(&shell, Some(id), vcx));
    press(vcx, "escape");
    settle(vcx);
    assert!(focused(&shell, Some(id), vcx));
}

#[gpui::test]
fn a_stale_rename_can_be_tried_again_with_what_was_typed(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-stale");
    let id = create(&shell, "Feast", vcx);
    choose(vcx, "Feast", 0);
    rename_elsewhere(&shell, &slot, id, "Elsewhere", vcx);
    name_it(vcx, "Mine");
    wait_toast(
        &shell,
        "Couldn't save. This Theme changed in the meantime. Try again.",
        vcx,
    );
    assert_eq!(
        description(&shell, vcx).as_deref(),
        Some("Now called Elsewhere.")
    );
    press(vcx, "enter");
    wait_toast(&shell, "Renamed to Mine.", vcx);
    assert_eq!(names(&shell, vcx), ["Mine"]);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn renaming_a_theme_that_is_gone_says_so_and_leaves_only_cancel(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    *fake.themes.borrow_mut() = vec![plain_record(3)];
    let (shell, vcx) = over(cx, fake.clone());
    choose(vcx, "Parish", 0);
    // The offered name is selected, so this blanks it.
    press(vcx, "backspace");
    settle(vcx);
    let line = vcx.debug_bounds("control-unavailable").expect("a reason");
    fake.themes.borrow_mut().clear();
    name_it(vcx, "Mine");
    settle(vcx);
    let gone = "This Theme is no longer here.";
    assert_eq!(description(&shell, vcx).as_deref(), Some(gone));
    // A wrapped reason would move the buttons.
    let reason = vcx.debug_bounds("control-unavailable").expect("a reason");
    assert_eq!(reason.size.height, line.size.height);
    let naming =
        library(&shell, vcx).read_with(vcx, |library, _| library.naming().expect("open").clone());
    naming.read_with(vcx, |naming, cx| {
        assert_eq!(naming.field().value(cx).as_ref(), "Mine");
        assert!(!naming.availability(cx).is_available());
    });
    press(vcx, "escape");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx), None);
}

#[gpui::test]
fn the_naming_dialog_follows_a_change_of_interface_size(cx: &mut TestAppContext) {
    let (shell, vcx) = over(cx, Rc::default());
    click(vcx, "themes-create");
    settle(vcx);
    let height = |vcx: &mut VisualTestContext| {
        let body = vcx.debug_bounds("theme-name-dialog").expect("drawn");
        body.size.height
    };
    let before = height(vcx);
    press(vcx, "ctrl-= ctrl-=");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Create parish theme"));
    assert!(height(vcx) > before);
}
