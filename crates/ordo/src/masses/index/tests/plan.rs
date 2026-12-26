//! The page of one Mass: what it says, and the way back.

use domain::mass_planning::PlanRecord;
use gpui::{
    Focusable as _, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, TestAppContext, px, size,
};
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
fn enter_opens_a_mass_with_its_details_and_its_outline(cx: &mut TestAppContext) {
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
    assert!(page.present("button-Add"));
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
fn the_row_left_by_a_press_is_the_one_marked_on_the_way_back(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-page-marked", week);
    let masses = page.masses();
    // As after a step that left its own row marked.
    masses.update(page.vcx, |masses, _| {
        masses.selected = [Key::Plan(week.evening)].into();
    });
    double_press(&mut page, "mass-row-All Saints-09:00");

    page.click("masses-plan-back");

    let marked = masses.read_with(page.vcx, |masses, _| {
        masses.selected.iter().copied().collect::<Vec<_>>()
    });
    assert_eq!(marked, [Key::Plan(week.late)]);
    page.close();
}

#[gpui::test]
fn the_row_of_a_mass_left_by_the_rail_is_marked(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-page-rail-marked", week);
    let masses = page.masses();
    double_press(&mut page, "mass-row-All Saints-09:00");

    page.click("button-Library");
    page.click("button-Masses");

    let marked = masses.read_with(page.vcx, |masses, _| {
        masses.selected.iter().copied().collect::<Vec<_>>()
    });
    assert_eq!(marked, [Key::Plan(week.late)]);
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

/// The 1366 by 768 window at 200% text.
fn small(page: &mut Opened<'_>) {
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    page.shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);
}

#[gpui::test]
fn alt_left_leaves_the_page_from_wherever_the_keyboard_is(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-page-alt-left", week);
    for selector in [
        "masses-plan-Celebration-All Saints",
        "plan-save-state-Saved",
        "shell-rail",
    ] {
        open_early(&mut page);
        page.click(selector);
        assert!(opened(&mut page).is_some(), "{selector}");
        page.press("alt-left");
        assert_eq!(opened(&mut page), None, "after a click on {selector}");
    }

    open_early(&mut page);
    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        let handle = shell.focus_handle(cx);
        window.focus(&handle, cx);
    });
    page.press("alt-left");
    assert_eq!(
        opened(&mut page),
        None,
        "after the shell takes the keyboard"
    );
    page.close();
}

#[gpui::test]
fn the_last_details_are_reached_by_keyboard_at_double_size(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-page-details", week);
    open_early(&mut page);
    small(&mut page);
    // At this size the details are in the Inspector's slideover.
    page.click("button-Inspector");
    // Tab as far as the list of details, then go to its end.
    let mut last = None;
    for _ in 0..4 {
        page.press("tab end");
        last = page.vcx.debug_bounds("masses-plan-Anticipated-No");
        if last.is_some_and(|last| last.bottom() <= px(768.0)) {
            break;
        }
    }
    let last = last.expect("drawn");
    let shown = last.top() >= px(0.0) && last.bottom() <= px(768.0);
    assert!(shown, "{last:?}");

    page.press("home");
    let first = page.vcx.debug_bounds("masses-plan-Celebration-All Saints");
    let first = first.expect("drawn");
    let shown = first.top() >= px(0.0) && first.bottom() <= px(768.0);
    assert!(shown, "{first:?}");
    page.close();
}

#[gpui::test]
fn a_held_enter_opens_the_page_and_leaves_it_up(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-page-held", week);
    page.click("mass-row-All Saints-06:00");
    let keystroke = Keystroke::parse("enter").expect("key");
    for is_held in [false, true, true] {
        page.vcx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held,
            prefer_character_input: false,
        });
        settle(page.vcx);
    }
    page.vcx.simulate_event(KeyUpEvent { keystroke });
    settle(page.vcx);

    assert_eq!(opened(&mut page), Some(week.early));
    page.close();
}

#[gpui::test]
fn an_archived_mass_that_is_past_says_both(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-page-both", week);
    page.tab(1);
    double_press(&mut page, "mass-row-Thirtieth Sunday-07:00");
    let plan = opened(&mut page).expect("open");

    let archived = page.slot.archive(PlanRecord::Plan(plan));
    write(&mut page, archived);

    assert!(page.present("masses-plan-archived"));
    assert!(page.present("masses-plan-past"));
    page.close();
}

#[gpui::test]
fn records_that_cannot_be_read_can_be_tried_again(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-page-retry", week);
    open_early(&mut page);
    page.source.fail_reads.set(true);
    page.reload();
    assert!(page.present("masses-plan-unavailable"));

    page.source.fail_reads.set(false);
    page.click("button-Try again");
    page.wait_ready();

    assert!(page.present("masses-plan-Time-06:00"));
    page.close();
}

#[gpui::test]
fn a_long_title_is_whole_on_hover(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-page-title", |parish| {
        let title = "The Solemnity of Our Lord Jesus Christ, King of the Universe ".repeat(4);
        let celebration = parish.celebration(title.trim(), "2026-11-01");
        parish.plan(&celebration, at("06:00"));
    });
    let masses = page.masses();
    let plan = masses.read_with(page.vcx, |masses, cx| {
        let records = masses.store.read(cx).records();
        records.plans.plans().next().map(|plan| plan.id())
    });
    masses.update(page.vcx, |masses, cx| {
        masses.open_plan(plan.expect("a plan"), cx);
    });
    settle(page.vcx);

    let title = page.vcx.debug_bounds("masses-plan-title").expect("drawn");
    page.vcx
        .simulate_mouse_move(title.center(), None, Modifiers::default());
    page.vcx
        .executor()
        .advance_clock(ui::primitives::button::TOOLTIP_SHOW_DELAY);
    page.vcx.run_until_parked();

    assert!(page.present("control-tooltip"));
    page.close();
}

#[gpui::test]
fn coming_back_keeps_the_list_where_it_was_scrolled(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-page-scroll", |parish| {
        for day in 10..=30 {
            let celebration = parish.celebration(&format!("Day {day}"), &format!("2026-11-{day}"));
            parish.plan(&celebration, at("06:00"));
        }
    });
    let masses = page.masses();
    let offset = |page: &mut Opened<'_>| {
        masses.read_with(page.vcx, |masses, _| masses.scroll().handle().offset())
    };
    for _ in 0..40 {
        page.press("tab");
        if page.focused().is_some() {
            break;
        }
    }
    // Groups and plans take turns, so an odd step is a plan.
    page.press(&"down ".repeat(29));
    let before = offset(&mut page);
    assert!(before.y < px(0.0), "the list is scrolled");
    let row = page.focused();
    page.press("enter");
    assert!(opened(&mut page).is_some());

    page.press("alt-left");

    assert_eq!(offset(&mut page), before);
    assert!(row.is_some());
    page.close();
}

#[gpui::test]
fn an_anticipated_mass_opened_from_archive_says_its_earlier_date(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-page-anticipated", |parish| {
        let week = week(parish);
        parish.archive(PlanRecord::Plan(week.evening));
        week
    });
    page.tab(2);

    double_press(&mut page, "mass-row-All Saints-18:00");

    assert_eq!(opened(&mut page), Some(week.evening));
    for said in [
        "masses-plan-archived",
        "masses-plan-Anticipated-Yes",
        "masses-plan-Mass date-Sat 31 Oct 2026",
        "masses-plan-Celebration date-Sun 1 Nov 2026",
    ] {
        assert!(page.present(said), "{said}");
    }
    page.press("alt-left");
    assert_eq!(page.focused(), Some(Key::Plan(week.evening)));
    page.close();
}
