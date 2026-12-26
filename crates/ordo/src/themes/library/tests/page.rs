//! What the page shows, and when its specimens are made.

use ui::environment::{EnvironmentChange, InterfaceScale};

use super::*;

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
fn cards_and_their_menus_stay_inside_a_narrow_window_at_200_percent(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "library-narrow");
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    create(&shell, "Feast", vcx);
    shell.read_with(vcx, |shell, _| {
        let scale = shell.environment().preferences().scale;
        assert_eq!(scale, InterfaceScale::Percent200);
    });
    for selector in ["theme-card-Feast", "button-More actions for Feast"] {
        let bounds = vcx.debug_bounds(selector).expect("drawn");
        assert!(bounds.right() <= px(1366.0), "{selector} is cut off");
    }
    click(vcx, "button-More actions for Feast");
    settle(vcx);
    for selector in ["choice-0", "choice-1", "choice-2", "choice-3"] {
        assert!(
            vcx.debug_bounds(selector).is_some(),
            "{selector} is not drawn"
        );
        let row = vcx.debug_bounds(selector).expect("an open menu row");
        assert!(row.left() >= px(0.0) && row.top() >= px(0.0), "{selector}");
        assert!(row.right() <= px(1366.0), "{selector} is cut off");
        assert!(row.bottom() <= px(768.0), "{selector} is below the window");
    }
    close(vcx, &slot, &dir);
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
    assert_eq!(
        actions,
        [
            CardAction::Archive,
            CardAction::SetOrdoBlack,
            CardAction::History
        ]
    );
    assert!(broken.menu[0].1.reason().is_some());
    assert_eq!(system(&shell, vcx).statuses, [Status::BuiltIn]);

    settle(vcx);
    choose(vcx, DAMAGED, 1);
    wait(vcx, |cx| {
        system(&shell, cx).statuses.contains(&Status::ParishDefault)
    });
    assert_eq!(*fake.defaults_set.borrow(), [None]);
    let broken = cards(&shell, vcx).remove(2);
    let actions: Vec<_> = broken.menu.iter().map(|(action, _)| *action).collect();
    assert_eq!(actions, [CardAction::Archive, CardAction::History]);
    assert!(broken.menu[0].1.is_available());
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

#[gpui::test]
fn archived_themes_alone_are_not_called_no_themes(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    let mut old = plain_record(3);
    old.archived_at = Some(old.created_at);
    *fake.themes.borrow_mut() = vec![old];
    let (shell, vcx) = over(cx, fake);
    assert!(present(vcx, "themes-all-archived"));
    assert!(!present(vcx, "themes-empty"));
    assert!(present(vcx, "themes-empty-create"));
    click(vcx, "themes-empty-show-archived");
    settle(vcx);
    assert_eq!(names(&shell, vcx), ["Parish"]);
}

#[gpui::test]
fn a_narrow_header_shows_archived_as_its_icon_and_keeps_every_action_inside(
    cx: &mut TestAppContext,
) {
    let fake = Rc::new(Fake::default());
    let mut old = plain_record(4);
    old.archived_at = Some(old.created_at);
    *fake.themes.borrow_mut() = vec![plain_record(3), old];
    let (shell, vcx) = over(cx, fake);
    shell.update(vcx, |shell, cx| {
        let scale = EnvironmentChange::SetScale(InterfaceScale::Percent200);
        shell.change_from_settings(scale, cx);
        shell.hold_present(cx);
    });
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    settle(vcx);

    let toggle = vcx
        .debug_bounds("button-Show archived (1)")
        .expect("the toggle");
    assert_eq!(toggle.size.width, toggle.size.height);
    for control in [
        "themes-show-archived",
        "button-Create parish theme",
        "button-Checking last session\u{2026}",
    ] {
        let bounds = vcx.debug_bounds(control).expect(control);
        assert!(bounds.right() <= px(1366.0), "{control}: {bounds:?}");
    }
}

#[gpui::test]
fn specimens_are_made_only_while_the_page_is_shown(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    let sound = plain_record(3);
    let mut old = plain_record(4);
    old.archived_at = Some(old.created_at);
    let (id, archived) = (sound.theme.id(), old.theme.id());
    *fake.themes.borrow_mut() = vec![sound, old];
    let store = cx.new(|cx| LibraryStore::with_library(Default::default(), cx));
    let (shell, vcx) = open_shell_at(cx, store, Destination::Masses);
    shell.update(vcx, |shell, cx| shell.set_theme_source(fake, cx));
    settle(vcx);
    assert!(
        !has_picture(&shell, None, vcx),
        "composed before it was asked"
    );
    assert!(!has_picture(&shell, Some(id), vcx));

    let open = |vcx: &mut VisualTestContext, destination| {
        vcx.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.open(destination, window, cx));
        });
        settle(vcx);
    };
    open(vcx, Destination::Themes);
    wait(vcx, |cx| has_picture(&shell, Some(id), cx));
    assert!(has_picture(&shell, None, vcx));
    assert!(!has_picture(&shell, Some(archived), vcx), "it is hidden");
    click(vcx, "themes-show-archived");
    wait(vcx, |cx| has_picture(&shell, Some(archived), cx));

    open(vcx, Destination::Masses);
    for card in [None, Some(id), Some(archived)] {
        assert!(!has_picture(&shell, card, vcx), "kept after leaving");
    }
    open(vcx, Destination::Themes);
    wait(vcx, |cx| has_picture(&shell, Some(id), cx));
}

#[gpui::test]
fn one_specimen_picture_is_decoded_at_a_time(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    let pictured = |n| {
        let mut one = pictured_record();
        one.theme = Theme::new(
            ThemeId::from_entity(entity(n)),
            "Pictured",
            one.theme.settings().clone(),
            one.theme.revision(),
        )
        .expect("theme");
        one
    };
    *fake.themes.borrow_mut() = vec![pictured(31), pictured(32), pictured(33)];
    let gate = hold(&fake.hold_pictures);
    let (_shell, vcx) = over(cx, fake.clone());
    assert_eq!(fake.pictures_asked.get(), 1);
    drop(gate);
    wait(vcx, |_| fake.pictures_asked.get() == 3);
}

#[gpui::test]
fn a_picture_that_could_not_be_read_is_tried_again_on_the_next_reload(cx: &mut TestAppContext) {
    let fake = Rc::new(Fake::default());
    *fake.themes.borrow_mut() = vec![pictured_record()];
    fake.picture_answers
        .borrow_mut()
        .extend([Err(StorageError::Busy), Ok(Ok(png()))]);
    let (shell, vcx) = over(cx, fake.clone());
    wait(vcx, |cx| {
        cards(&shell, cx)[0].statuses == [Status::Degraded]
    });
    assert_eq!(fake.pictures_asked.get(), 1, "not retried in a loop");
    let store = library(&shell, vcx).read_with(vcx, |library, _| library.store().clone());
    store.update(vcx, |store, cx| store.reload(cx));
    wait(vcx, |cx| cards(&shell, cx)[0].statuses.is_empty());
    assert_eq!(fake.pictures_asked.get(), 2);
}
