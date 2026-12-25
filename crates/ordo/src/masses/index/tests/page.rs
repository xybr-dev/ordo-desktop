//! What the lists show, how they are narrowed and reached, and their states.

use domain::mass_planning::PlanRecord;
use gpui::{Modifiers, MouseButton, TestAppContext, px, size};
use ui::{environment::EnvironmentChange, environment::InterfaceScale, tokens};

use super::*;
use crate::shell::rail::Destination;

#[gpui::test]
fn ordo_opens_on_celebrations_grouped_above_their_mass_plans(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-groups", week);

    assert_eq!(page.titles(Tab::Upcoming), ["All Saints", "All Souls"]);
    // By date and time, the anticipated one the evening before.
    assert_eq!(
        page.times(Tab::Upcoming, "All Saints"),
        ["18:00", "06:00", "09:00"]
    );
    let saints = page.group(Tab::Upcoming, "All Saints");
    assert_eq!(
        saints.accessible_name(),
        "All Saints on Sun 1 Nov 2026. White. 3 Masses. 0 of 3 ready."
    );
    let names: Vec<String> = saints
        .rows
        .iter()
        .map(|row| row.accessible_name())
        .collect();
    assert_eq!(
        names,
        [
            "The 18:00 Mass of All Saints on Sat 31 Oct 2026. Anticipated. Cebuano. \
             Koro San Roque. Fr. Ramon Abellana. Incomplete (1) \u{b7} 1 warning.",
            "The 06:00 Mass of All Saints on Sun 1 Nov 2026. Cebuano. No choir. No presider. \
             Incomplete (1).",
            "The 09:00 Mass of All Saints on Sun 1 Nov 2026. English. Youth Choir. \
             Fr. Jun Tabada. Incomplete (1) \u{b7} 1 warning.",
        ]
    );
    for drawn in [
        "celebration-row-All Saints",
        "mass-row-All Saints-06:00",
        "chip-Anticipated",
        "status-0 of 3 ready",
        "readiness-Incomplete (1)",
        "status-No Mass plans",
        "masses-filters",
    ] {
        assert!(page.present(drawn), "{drawn}");
    }
    assert_eq!(page.group(Tab::Upcoming, "All Souls").count, 0);
    assert!(page.present("header-new-celebration"));
    assert!(page.present("add-mass-All Saints"));
    assert!(page.present("add-first-mass-All Souls"));
    page.close();
}

#[gpui::test]
fn ordo_starts_on_masses_with_its_four_tabs_side_by_side(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-tabs", week);
    page.shell.read_with(page.vcx, |shell, cx| {
        assert_eq!(shell.destination(), Destination::Masses);
        assert_eq!(shell.local_view(cx), Some("Upcoming"));
    });
    let tabs = ["tab-0", "tab-1", "tab-2", "tab-3"].map(|tab| {
        let drawn = page.vcx.debug_bounds(tab);
        drawn.unwrap_or_else(|| panic!("{tab} is drawn"))
    });
    for pair in tabs.windows(2) {
        assert!(pair[0].right() <= pair[1].left());
        assert_eq!(pair[0].top(), pair[1].top());
    }

    for (at, name) in ["Upcoming", "History", "Archive", "Templates"]
        .into_iter()
        .enumerate()
    {
        page.tab(at);
        let view = page
            .shell
            .read_with(page.vcx, |shell, cx| shell.local_view(cx));
        assert_eq!(view, Some(name));
    }
    page.close();
}

#[gpui::test]
fn upcoming_is_ordered_by_each_celebrations_earliest_mass_not_its_date(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-earliest", |parish| {
        // By date and title alone these would run the other way about.
        let saturday = parish.celebration("Saturday", "2026-10-31");
        parish.plan(&saturday, at("19:00"));
        let sunday = parish.celebration("Sunday", "2026-11-01");
        parish.plan(
            &sunday,
            Planned {
                anticipated: true,
                ..at("18:00")
            },
        );
        // With no Mass, the start of its own date.
        parish.celebration("Unplanned", "2026-10-31");
    });

    assert_eq!(
        page.titles(Tab::Upcoming),
        ["Unplanned", "Sunday", "Saturday"]
    );
    page.close();
}

#[gpui::test]
fn each_menu_offers_what_belongs_to_the_celebration_or_to_the_mass(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-menus", week);
    let saints = page.group(Tab::Upcoming, "All Saints");
    let offered = |entries: &[super::super::model::MenuEntry]| {
        entries.iter().map(|entry| entry.1).collect::<Vec<_>>()
    };

    assert_eq!(
        offered(&saints.actions),
        [
            "Add Mass",
            "Edit details",
            "Reuse for another Celebration",
            "Archive"
        ]
    );
    for row in &saints.rows {
        assert_eq!(
            offered(&row.actions),
            ["Open", "Reuse", "Duplicate", "Archive"]
        );
    }
    page.close();
}

#[gpui::test]
fn history_runs_latest_first_and_starts_all_but_four_groups_closed(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-history", |parish| {
        for day in 1..=6 {
            let title = format!("Day {day}");
            let celebration = parish.celebration(&title, &format!("2026-10-0{day}"));
            parish.plan(&celebration, at("06:00"));
        }
    });
    page.tab(1);

    assert_eq!(
        page.titles(Tab::History),
        ["Day 6", "Day 5", "Day 4", "Day 3", "Day 2", "Day 1"]
    );
    assert!(page.present("mass-row-Day 3-06:00"));
    assert!(
        !page.present("mass-row-Day 2-06:00"),
        "older groups are closed"
    );
    page.click("button-Expand Day 2 on Fri 2 Oct 2026");
    assert!(page.present("mass-row-Day 2-06:00"));
    page.close();
}

#[gpui::test]
fn a_celebration_moves_to_history_at_midnight_without_a_restart(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-midnight", week);
    page.clock.set(moment(11, 1, 23, 59));
    // A new source and clock start the wait from that time.
    let (source, clock) = (page.source.clone(), page.clock.clone());
    page.vcx.update(|window, cx| {
        page.shell
            .update(cx, |shell, cx| shell.set_masses(source, clock, window, cx));
    });
    page.wait_ready();
    assert_eq!(page.titles(Tab::Upcoming), ["All Saints", "All Souls"]);

    page.clock.set(moment(11, 2, 0, 0));
    page.vcx.executor().advance_clock(Duration::from_secs(62));
    page.vcx.run_until_parked();

    assert!(!page.present("celebration-row-All Saints"));
    assert_eq!(page.titles(Tab::Upcoming), ["All Souls"]);
    assert_eq!(
        page.titles(Tab::History),
        ["All Saints", "Thirtieth Sunday"]
    );
    page.close();
}

#[gpui::test]
fn the_date_is_checked_again_when_ordo_gets_focus(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-focus-date", week);
    page.click("celebration-All Saints");
    page.vcx.deactivate_window();
    page.clock.set(moment(11, 2, 8, 0));
    assert!(page.present("celebration-row-All Saints"));

    page.vcx.update(|window, _| window.activate_window());
    page.vcx.run_until_parked();

    assert!(!page.present("celebration-row-All Saints"));
    settle(page.vcx);
    assert_eq!(page.focused(), Some(Key::Celebration(week.all_souls)));
    page.close();
}

/// Types `text` over the search.
fn search(page: &mut Opened<'_>, text: &str) {
    page.click("masses-search");
    page.vcx.simulate_keystrokes("ctrl-a");
    page.vcx.simulate_input(text);
    settle(page.vcx);
}

#[gpui::test]
fn search_covers_titles_choirs_presiders_and_locations(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-search", week);
    for found in ["saints", "koro  san", "TABADA", "san isidro"] {
        search(&mut page, found);
        assert_eq!(page.titles(Tab::Upcoming), ["All Saints"], "{found}");
    }
    search(&mut page, "souls");
    assert_eq!(page.titles(Tab::Upcoming), ["All Souls"]);
    search(&mut page, "nothing like it");
    assert!(page.present("masses-no-match"));

    page.click("masses-clear");

    assert_eq!(page.titles(Tab::Upcoming), ["All Saints", "All Souls"]);
    assert!(!page.present("masses-clear"));
    page.close();
}

#[gpui::test]
fn a_group_with_no_matching_plan_says_so_instead_of_vanishing(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-filters", week);
    let (languages, choirs) = page
        .masses()
        .read_with(page.vcx, |masses, cx| masses.choices(cx));
    assert_eq!(languages, ["Cebuano", "English"]);
    let choirs: Vec<String> = choirs.into_iter().map(|(_, name)| name).collect();
    assert_eq!(choirs, ["Koro San Roque", "Youth Choir", "No choir"]);

    page.click("masses-language");
    page.click("choice-2");
    assert_eq!(page.times(Tab::Upcoming, "All Saints"), ["09:00"]);
    page.click("masses-choir");
    page.click("choice-1");

    let saints = page.group(Tab::Upcoming, "All Saints");
    assert!(saints.rows.is_empty());
    assert_eq!(saints.count, 3);
    assert!(page.present("celebration-row-All Saints"));
    page.click("masses-clear");
    assert_eq!(page.times(Tab::Upcoming, "All Saints").len(), 3);
    page.close();
}

#[gpui::test]
fn the_archive_is_searched_but_not_filtered(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-archive-search", |parish| {
        let week = week(parish);
        parish.archive(PlanRecord::Celebration(week.all_saints));
    });
    page.tab(2);
    assert!(page.present("masses-search"));
    assert!(!page.present("masses-language"));
    assert!(!page.present("masses-choir"));
    search(&mut page, "tabada");
    assert_eq!(page.titles(Tab::Archive), ["All Saints"]);
    search(&mut page, "souls");
    assert!(page.present("masses-no-match"));
    page.close();
}

#[gpui::test]
fn an_empty_parish_offers_the_templates_tab(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "masses-empty", |_| {});
    assert!(page.present("masses-nothing"));
    assert!(!page.present("masses-filters"));

    page.click("button-Open Templates");

    page.shell.read_with(page.vcx, |shell, cx| {
        assert_eq!(shell.destination(), Destination::Masses);
        assert_eq!(shell.local_view(cx), Some("Templates"));
    });
    page.close();
}

#[gpui::test]
fn loading_and_a_failed_read_are_shown_with_a_way_to_try_again(cx: &mut TestAppContext) {
    let gate = Rc::new(RefCell::new(None));
    let held = gate.clone();
    let (mut page, _) = open_unread(
        cx,
        "masses-loading",
        move |source| {
            source.fail_reads.set(true);
            *held.borrow_mut() = Some(source.hold());
        },
        week,
    );
    assert!(page.present("masses-loading"));

    drop(gate.borrow_mut().take());
    wait(page.vcx, |cx| present(cx, "masses-unavailable"));
    page.source.fail_reads.set(false);
    page.click("button-Try again");
    page.wait_ready();

    assert!(page.present("celebration-row-All Saints"));
    page.close();
}

#[gpui::test]
fn damaged_records_are_rows_of_their_own_and_hide_no_others(cx: &mut TestAppContext) {
    let broken = Rc::new(RefCell::new(Vec::new()));
    let listed = broken.clone();
    let (mut page, _) = open(cx, "masses-damaged", |parish| {
        let week = week(parish);
        listed.borrow_mut().extend([
            PlanRecord::Plan(week.late),
            PlanRecord::Celebration(week.all_souls),
        ]);
    });
    page.source.damaged.replace(broken.borrow().clone());
    let masses = page.masses();
    masses.update(page.vcx, |masses, cx| {
        masses.store.update(cx, |store, cx| store.reload(cx));
    });
    page.vcx.run_until_parked();
    settle(page.vcx);

    assert_eq!(
        page.titles(Tab::Upcoming),
        ["All Saints", "Celebration that can\u{2019}t be read"]
    );
    assert_eq!(
        page.times(Tab::Upcoming, "All Saints"),
        ["18:00", "06:00", ""]
    );
    assert!(page.present("mass-row-All Saints-unreadable"));
    assert!(page.present("status-1 can\u{2019}t be read"));
    assert_eq!(
        page.group(Tab::Upcoming, "All Saints").accessible_name(),
        "All Saints on Sun 1 Nov 2026. White. 3 Masses. 1 can\u{2019}t be read. \
         0 of 3 ready."
    );

    let name = format!("a Mass that can\u{2019}t be read, of {SAINTS}");
    page.choose(&name, 1);
    page.wait_toast(&format!("Archived {name}."));
    let saints = page.group(Tab::Archive, "All Saints");
    let actions: Vec<&str> = saints.rows[0].actions.iter().map(|a| a.1).collect();
    assert_eq!(actions, ["Open", "Restore", "Delete permanently\u{2026}"]);
    page.close();
}

#[gpui::test]
fn a_celebration_is_listed_in_archive_for_a_damaged_plan_alone(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-damaged-archived", |parish| {
        let week = week(parish);
        parish.archive(PlanRecord::Plan(week.early));
        week
    });
    page.source
        .damaged
        .borrow_mut()
        .push(PlanRecord::Plan(week.early));
    page.reload();
    page.tab(2);

    let saints = page.group(Tab::Archive, "All Saints");
    assert!(saints.actions.is_empty(), "the Celebration is not archived");
    assert_eq!(
        saints.accessible_name(),
        "All Saints on Sun 1 Nov 2026. White. 1 Mass. 1 can\u{2019}t be read."
    );
    assert!(!page.present("status-0 of 1 ready"));
    assert!(page.present("mass-row-All Saints-unreadable"));
    page.close();
}

#[gpui::test]
fn damaged_plans_of_no_celebration_are_listed_together(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-orphans", week);
    page.source
        .damaged
        .borrow_mut()
        .push(PlanRecord::Plan(week.early));
    page.source.orphans.borrow_mut().push(week.early);
    page.reload();
    let others = "Masses that can\u{2019}t be read";
    assert_eq!(
        page.titles(Tab::Upcoming),
        ["All Saints", "All Souls", others]
    );
    assert!(page.group(Tab::Upcoming, others).actions.is_empty());

    page.choose("a Mass that can\u{2019}t be read", 1);
    page.wait_toast("Archived a Mass that can\u{2019}t be read.");

    assert_eq!(page.titles(Tab::Upcoming), ["All Saints", "All Souls"]);
    assert_eq!(page.titles(Tab::Archive), [others]);
    page.close();
}

#[gpui::test]
fn plans_alike_in_time_are_told_apart_by_name(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-alike", |parish| {
        let celebration = parish.celebration("All Saints", "2026-11-01");
        parish.plan(&celebration, at("06:00"));
        parish.plan(
            &celebration,
            Planned {
                language: "English",
                ..at("06:00")
            },
        );
        for _ in 0..2 {
            parish.plan(&celebration, at("09:00"));
        }
    });

    let rows = page.group(Tab::Upcoming, "All Saints").rows;
    let mut names: Vec<String> = rows.into_iter().map(|row| row.name).collect();
    names.sort();

    assert_eq!(
        names,
        [
            format!("{EARLY}, Cebuano"),
            format!("{EARLY}, English"),
            format!("the 09:00 Mass of {SAINTS} (1 of 2)"),
            format!("the 09:00 Mass of {SAINTS} (2 of 2)"),
        ]
    );
    page.close();
}

#[gpui::test]
fn groups_and_rows_are_reached_and_opened_by_keyboard_and_right_click(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-keys", week);
    let (saints, souls) = (
        Key::Celebration(week.all_saints),
        Key::Celebration(week.all_souls),
    );
    page.click("celebration-All Saints");
    assert_eq!(page.focused(), Some(saints));
    page.press("down");
    assert_eq!(page.focused(), Some(Key::Plan(week.evening)));
    page.press("down down down");
    assert_eq!(page.focused(), Some(souls));
    page.press("up");
    assert_eq!(page.focused(), Some(Key::Plan(week.late)));
    page.press("left");
    assert_eq!(page.focused(), Some(saints), "Left goes to the group");

    page.press("left");
    assert!(!page.present("mass-row-All Saints-06:00"));
    page.press("down");
    assert_eq!(page.focused(), Some(souls), "a closed group is one row");
    page.press("up right");
    assert!(page.present("mass-row-All Saints-06:00"));
    page.press("enter");
    assert!(!page.present("mass-row-All Saints-06:00"));
    page.press("space");
    assert!(page.present("mass-row-All Saints-06:00"));

    // A group with no rows closes at the first press too.
    page.press("down down down down enter");
    assert_eq!(page.focused(), Some(souls));
    let masses = page.masses();
    let folded = masses.read_with(page.vcx, |masses, _| {
        masses.folded.get(&(Tab::Upcoming, souls)).copied()
    });
    assert_eq!(folded, Some(true));
    page.press("up up up up");
    assert_eq!(page.focused(), Some(saints));

    // Enter on a plan opens its page, and Back returns to the row.
    page.press("down enter");
    assert!(page.present("masses-plan"));
    page.press("alt-left");
    assert_eq!(page.focused(), Some(Key::Plan(week.evening)));
    page.shell.read_with(page.vcx, |shell, _| {
        assert!(shell.editing().is_none());
    });
    page.press("shift-f10");
    assert!(
        page.present("choice-0"),
        "the menu key opens the row's menu"
    );
    page.press("escape");

    let row = page
        .vcx
        .debug_bounds("mass-row-All Saints-09:00")
        .expect("drawn");
    page.vcx
        .simulate_mouse_down(row.center(), MouseButton::Right, Modifiers::default());
    page.vcx
        .simulate_mouse_up(row.center(), MouseButton::Right, Modifiers::default());
    settle(page.vcx);
    assert!(page.present("choice-0"), "so does right-click");
    page.close();
}

#[gpui::test]
fn the_list_is_one_tab_stop_that_stays_with_the_row_last_used(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-tab-stop", week);
    let saints = Key::Celebration(week.all_saints);
    page.click("celebration-All Saints");
    page.press("down");
    let early = Some(Key::Plan(week.evening));
    assert_eq!(page.focused(), early);

    page.press("tab");
    assert_eq!(page.within(), early, "the row's own menu");
    assert_eq!(page.focused(), None);
    page.press("tab");
    assert_eq!(page.within(), None, "and then out of the list");
    page.press("shift-tab shift-tab");
    assert_eq!(
        page.focused(),
        early,
        "back to the same row, not {saints:?}"
    );
    page.close();
}

/// A Celebration folds its plans away by shrinking them up into its header
/// over `160ms`, and grows them back the same way (`DESIGN.md`).
#[gpui::test]
fn a_celebration_folds_its_plans_with_motion(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-fold", week);
    let height = |page: &mut Opened<'_>| {
        let group = page.vcx.debug_bounds("celebration-group-All Saints");
        group.expect("drawn").size.height
    };
    let step = |page: &mut Opened<'_>, millis: u16| {
        page.vcx
            .executor()
            .advance_clock(Duration::from_millis(millis.into()));
        page.vcx.update(|window, _| window.refresh());
        page.vcx.run_until_parked();
    };
    let open_height = height(&mut page);
    click(page.vcx, "button-Collapse All Saints on Sun 1 Nov 2026");
    step(&mut page, tokens::motion::STANDARD_DURATION_MS / 4);
    let folding = height(&mut page);
    step(&mut page, tokens::motion::STANDARD_DURATION_MS);
    let closed = height(&mut page);
    assert!(closed < folding && folding < open_height);

    click(page.vcx, "button-Expand All Saints on Sun 1 Nov 2026");
    step(&mut page, tokens::motion::STANDARD_DURATION_MS / 4);
    // The first frame of the plans only measures them; the next one shows how
    // far they have grown.
    step(&mut page, 0);
    let growing = height(&mut page);
    settle(page.vcx);
    assert!(closed < growing && growing < open_height);
    assert_eq!(height(&mut page), open_height);
    page.close();
}

/// Decision 309: a popup fades in while dropping `4px` from its trigger,
/// rather than zooming.
#[gpui::test]
fn a_popup_drops_into_place_from_its_trigger(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-popup", week);
    click(page.vcx, "masses-language");
    let step = |page: &mut Opened<'_>, millis: u16| {
        page.vcx
            .executor()
            .advance_clock(Duration::from_millis(millis.into()));
        page.vcx.update(|window, _| window.refresh());
        page.vcx.run_until_parked();
    };
    step(&mut page, tokens::motion::STANDARD_DURATION_MS / 4);
    let dropping = page.vcx.debug_bounds("selection-list").expect("open");
    step(&mut page, tokens::motion::STANDARD_DURATION_MS);
    let resting = page.vcx.debug_bounds("selection-list").expect("open");
    assert!(
        dropping.top() < resting.top(),
        "it starts above where it rests"
    );
    assert!(resting.top() - dropping.top() <= px(4.0));
    assert_eq!(dropping.size, resting.size, "nothing grows or rewraps");
    page.close();
}

#[gpui::test]
fn the_lists_hold_long_titles_at_1366_by_768_and_200_percent(cx: &mut TestAppContext) {
    const LONG: &str =
        "Pasidungog sa Mahal nga Birhen Maria sa Kaputli ug sa Kalinaw sa Katilingban";
    let (mut page, _) = open(cx, "masses-layout", |parish| {
        let choir =
            parish.choir("Koro sa Santo Ni\u{f1}o ug sa Mahal nga Birhen sa Kanunayng Panabang");
        let celebration = parish.celebration(LONG, "2026-11-01");
        for time in [
            "05:00", "06:00", "07:00", "08:00", "09:00", "10:00", "11:00",
        ] {
            parish.plan(&celebration, at(time));
        }
        parish.plan(
            &celebration,
            Planned {
                choir: Some(choir),
                presider: Some("Most Reverend Monsignor Bartolome de la Cruz Villanueva"),
                anticipated: true,
                ..at("18:00")
            },
        );
    });
    assert!(!page.present("scroll-indicator-masses-scroll"));

    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    page.shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);

    let inside = |page: &mut Opened<'_>, selector: String| {
        let bounds = page.vcx.debug_bounds(selector.clone().leak());
        let bounds = bounds.unwrap_or_else(|| panic!("{selector} is drawn"));
        assert!(bounds.left() >= px(0.0), "{selector}");
        assert!(bounds.right() <= px(1366.0), "{selector} is cut off");
    };
    for selector in [
        "masses-search".to_owned(),
        "masses-language".to_owned(),
        "masses-choir".to_owned(),
        "masses-readiness".to_owned(),
        format!("celebration-{LONG}"),
        format!("mass-row-{LONG}-18:00"),
        format!("button-More actions for {LONG} on Sun 1 Nov 2026"),
        format!("button-More actions for the 18:00 Mass of {LONG} on Sat 31 Oct 2026"),
    ] {
        inside(&mut page, selector);
    }
    assert!(
        page.present("scroll-indicator-masses-scroll"),
        "a list past the end of its column reports so"
    );
    page.close();
}
