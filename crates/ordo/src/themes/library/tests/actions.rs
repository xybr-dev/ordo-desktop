//! What a card's actions do.

use super::*;

#[gpui::test]
fn create_parish_theme_names_a_copy_of_ordo_black_and_opens_it_in_the_editor(
    cx: &mut TestAppContext,
) {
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
    let opened = library.read_with(vcx, |library, cx| {
        library.editor().map(|editor| editor.read(cx).id())
    });
    assert_eq!(opened, Some(Some(id)));
    click(vcx, "theme-editor-back");
    settle(vcx);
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
fn the_offered_theme_name_is_selected_so_typing_replaces_it(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-offered-name");
    click(vcx, "themes-empty-create");
    settle(vcx);

    vcx.simulate_input("Tema San Roque");
    settle(vcx);

    let typed = library(&shell, vcx).read_with(vcx, |library, cx| {
        let naming = library.naming().expect("open").read(cx);
        naming.field().value(cx).to_string()
    });
    assert_eq!(typed, "Tema San Roque");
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

    press(vcx, "escape");
    settle(vcx);
    create(&shell, "Lent", vcx);
    choose(vcx, "Lent", 2);
    wait(vcx, |cx| {
        cards(&shell, cx)[1].statuses == [Status::ParishDefault]
    });
    settle(vcx);
    choose(vcx, "Feast", 3);
    wait(vcx, |cx| names(&shell, cx) == ["Lent"]);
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
    wait(vcx, |cx| cards(&shell, cx)[0].statuses.is_empty());
    settle(vcx);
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
    let editing = |vcx: &mut VisualTestContext| {
        library(&shell, vcx).read_with(vcx, |library, _| library.editing())
    };
    tab_to_card(vcx, None);
    // **View** follows its card; the editor's **Themes** button goes back.
    press(vcx, "tab enter");
    settle(vcx);
    assert!(editing(vcx));
    press(vcx, "enter");
    settle(vcx);
    assert!(!editing(vcx));
    assert!(focused(&shell, None, vcx));
    // The menu comes after that button; its first row is Duplicate.
    press(vcx, "tab tab enter");
    settle(vcx);
    press(vcx, "enter");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Duplicate Ordo Black"));
    name_it(vcx, "Keys");
    wait_toast(&shell, "Created Keys.", vcx);
    let id = id_of(&shell, "Keys", vcx);
    assert!(focused(&shell, Some(id), vcx));
    // **Edit** opens a parish Theme the same way.
    press(vcx, "tab enter");
    settle(vcx);
    assert!(editing(vcx));
    press(vcx, "enter");
    settle(vcx);
    assert!(focused(&shell, Some(id), vcx));
    press(vcx, "tab tab enter");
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
fn renaming_can_be_undone(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-undo-rename");
    let id = create(&shell, "Feast", vcx);
    choose(vcx, "Feast", 0);
    name_it(vcx, "Fiesta");
    wait_toast(&shell, "Renamed to Fiesta.", vcx);
    click(vcx, "button-Undo");
    wait_toast(&shell, "Renamed to Feast.", vcx);
    assert_eq!(names(&shell, vcx), ["Feast"]);
    assert!(focused(&shell, Some(id), vcx));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn an_undo_that_is_refused_says_why(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-undo-refused");
    let id = create(&shell, "Feast", vcx);
    choose(vcx, "Feast", 0);
    name_it(vcx, "Fiesta");
    wait_toast(&shell, "Renamed to Fiesta.", vcx);
    rename_elsewhere(&shell, &slot, id, "Elsewhere", vcx);
    click(vcx, "button-Undo");
    wait_toast(
        &shell,
        "Couldn't undo. This Theme changed in the meantime.",
        vcx,
    );
    assert_eq!(names(&shell, vcx), ["Elsewhere"]);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn setting_the_parish_default_can_be_undone(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-undo-default");
    create(&shell, "Feast", vcx);
    choose(vcx, "Feast", 2);
    wait_toast(
        &shell,
        "Feast is the parish default for new Mass plans.",
        vcx,
    );
    click(vcx, "button-Undo");
    wait_toast(
        &shell,
        "Ordo Black is the parish default for new Mass plans.",
        vcx,
    );
    assert_eq!(cards(&shell, vcx)[0].statuses, []);
    assert!(
        system(&shell, vcx)
            .statuses
            .contains(&Status::ParishDefault)
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn restoring_can_be_undone(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-undo-restore");
    create(&shell, "Advent", vcx);
    choose(vcx, "Advent", 3);
    wait(vcx, |cx| names(&shell, cx).is_empty());
    settle(vcx);
    expire_toasts(vcx);
    click(vcx, "themes-show-archived");
    settle(vcx);
    click(vcx, "button-Restore");
    wait_toast(&shell, "Restored Advent.", vcx);
    click(vcx, "button-Undo");
    wait_toast(
        &shell,
        "Archived Advent. Mass plans that use it keep it.",
        vcx,
    );
    assert!(names(&shell, vcx).is_empty());
    assert!(present(vcx, "themes-all-archived"));
    close(vcx, &slot, &dir);
}
