//! The page of one Mass: what it says, and the way back.

use domain::mass_planning::PlanRecord;
use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, px, size};
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::*;
use crate::shell::rail::Destination;

fn write(page: &mut Opened<'_>, write: StoreFuture<()>) {
    page.vcx
        .foreground_executor()
        .block_test(write)
        .expect("written");
    page.reload();
}

fn double_press(page: &mut Opened<'_>, selector: &'static str) {
    let position = page.vcx.debug_bounds(selector).expect("drawn").center();
    page.vcx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    page.vcx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 2,
    });
    settle(page.vcx);
}

fn opened(page: &mut Opened<'_>) -> Option<MassPlanId> {
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, _| masses.opened())
}

/// Moves to the row of the 06:00 Mass and presses Enter.
fn open_early(page: &mut Opened<'_>) {
    page.click("mass-row-All Saints-06:00");
    page.press("enter");
}

#[gpui::test]
fn enter_opens_a_mass_with_its_details_and_a_read_only_outline(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-page", week);

    open_early(&mut page);

    assert_eq!(opened(&mut page), Some(week.early));
    for said in [
        "masses-plan-Celebration-All Saints",
        "masses-plan-Mass date-Sun 1 Nov 2026",
        "masses-plan-Time-06:00",
        "masses-plan-Language-Cebuano",
        "masses-plan-Choir-No choir",
        "masses-plan-Presider-No presider",
        "masses-plan-Location-No location",
        "masses-plan-Anticipated-No",
        "outline-item-Entrance Song",
        "button-Expand all",
    ] {
        assert!(page.present(said), "{said}");
    }
    assert!(!page.present("workspace-tabs"));
    assert!(!page.present("outline-grip-Entrance Song"));
    assert!(!page.present("button-Actions for Entrance Song"));
    assert!(!page.present("masses-plan-past"));
    page.close();
}

#[gpui::test]
fn a_double_press_and_the_open_entry_open_the_page(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-page-open", week);

    double_press(&mut page, "mass-row-All Saints-09:00");
    assert_eq!(opened(&mut page), Some(week.late));
    assert!(page.present("masses-plan-Location-Chapel of San Isidro"));

    page.click("masses-plan-back");
    page.choose(EARLY, 0);
    assert_eq!(opened(&mut page), Some(week.early));
    page.close();
}

#[gpui::test]
fn coming_back_restores_the_tab_strip_groups_search_and_focused_row(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-page-back", week);
    page.click("button-Collapse All Souls on Mon 2 Nov 2026");
    page.click("masses-search");
    page.vcx.simulate_input("All");
    settle(page.vcx);
    open_early(&mut page);
    assert!(!page.present("workspace-tabs"));

    page.click("masses-plan-back");

    assert!(page.present("workspace-tabs"));
    assert_eq!(opened(&mut page), None);
    assert_eq!(page.focused(), Some(Key::Plan(week.early)));
    assert!(page.present("celebration-row-All Souls"));
    assert!(page.present("button-Expand All Souls on Mon 2 Nov 2026"));
    let masses = page.masses();
    let query = masses.read_with(page.vcx, |masses, cx| masses.search.value(cx));
    assert_eq!(query, "All");
    page.close();
}

#[gpui::test]
fn a_past_mass_says_so_and_back_returns_to_history(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-page-past", week);
    page.tab(1);
    double_press(&mut page, "mass-row-Thirtieth Sunday-07:00");
    assert!(page.present("masses-plan-past"));

    page.click("masses-plan-back");

    let view = page
        .shell
        .read_with(page.vcx, |shell, cx| shell.local_view(cx));
    assert_eq!(view, Some("History"));
    assert!(page.present("mass-row-Thirtieth Sunday-07:00"));
    page.close();
}

#[gpui::test]
fn the_page_follows_a_mass_that_is_archived_and_then_removed(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-page-changes", week);
    open_early(&mut page);
    let record = PlanRecord::Plan(week.early);

    let archived = page.slot.archive(record);
    write(&mut page, archived);
    assert!(page.present("masses-plan-archived"));

    let deleted = page.slot.delete(record);
    write(&mut page, deleted);
    assert!(page.present("masses-plan-gone"));
    assert!(!page.present("masses-plan-Time-06:00"));

    page.press("alt-left");
    assert_eq!(page.focused(), Some(Key::Plan(week.late)), "the next row");
    page.close();
}

#[gpui::test]
fn a_damaged_mass_says_it_cant_be_read(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-page-damaged", week);
    open_early(&mut page);
    page.source
        .damaged
        .borrow_mut()
        .push(PlanRecord::Plan(week.early));

    page.reload();

    assert!(page.present("masses-plan-damaged"));
    assert!(!page.present("outline"));
    assert!(page.present("masses-plan-back"));
    page.close();
}

#[gpui::test]
fn an_answer_that_arrives_after_leaving_does_not_bring_the_page_back(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-page-slow", week);
    open_early(&mut page);
    let gate = page.source.hold();
    page.reload();

    page.click("masses-plan-back");
    drop(gate);
    page.vcx.run_until_parked();
    settle(page.vcx);

    assert_eq!(opened(&mut page), None);
    assert!(!page.present("masses-plan"));
    assert!(page.present("mass-row-All Saints-06:00"));
    page.close();
}

#[gpui::test]
fn another_destination_leaves_the_page(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-page-away", week);
    open_early(&mut page);

    page.click("button-Library");
    page.click("button-Masses");

    assert_eq!(opened(&mut page), None);
    assert!(page.present("masses-index"));
    let destination = page
        .shell
        .read_with(page.vcx, |shell, _| shell.destination());
    assert_eq!(destination, Destination::Masses);
    page.close();
}

#[gpui::test]
fn the_page_is_used_by_keyboard_alone_at_double_size(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-page-keyboard", week);
    // The row is focused before it can move off the small window.
    page.click("mass-row-All Saints-06:00");
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    page.shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);
    page.press("enter");

    let back = page.vcx.debug_bounds("masses-plan-back").expect("drawn");
    assert!(back.bottom() <= px(768.0));
    // The keyboard starts on Back.
    page.press("enter");

    assert_eq!(opened(&mut page), None);
    assert_eq!(page.focused(), Some(Key::Plan(week.early)));
    page.close();
}
