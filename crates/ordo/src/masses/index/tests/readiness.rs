//! Readiness on the lists and a Mass's page, over a real parish store.

use domain::{
    identity::SequenceCueId,
    mass_planning::{CueContent, ItemContent, PlanItem, SequenceCue},
    private_text::PrivateText,
    reusable_content::SlideContent,
    themes::{Background, ordo_black},
};
use gpui::{Entity, TestAppContext, px, size};
use storage::NewTheme;
use ui::{
    environment::{EnvironmentChange, InterfaceScale},
    overlay::Overlay,
};

use super::*;
use crate::masses::readiness::ReadinessStore;

const EVENING: &str = "mass-row-All Saints-18:00";

/// Saves one Slide saying `body` as the only item of `plan`.
fn say(slot: &StorageSlot, vcx: &mut TestAppContext, plan: MassPlanId, body: &str) {
    let read = slot.with(|storage| storage.mass_plan(plan)).expect("open");
    let record = vcx.foreground_executor().block_test(read).expect("plan");
    let parent = record.plan.revision();
    let mut content = MassPlanContent::from(&record.plan);
    let section = content.sections.sections()[0].id();
    let old: Vec<MassItemId> = content.sections.sections()[0]
        .items()
        .iter()
        .map(PlanItem::id)
        .collect();
    for old in old {
        content.sections.remove_item(old).expect("removed");
    }
    let slide = CueContent::Slide(SlideContent::Text {
        header: None,
        body: body.to_owned(),
        footer: None,
    });
    let sequence = ItemContent::CustomSequence(vec![SequenceCue {
        id: SequenceCueId::from_entity(fresh_entity()),
        content: slide,
    }]);
    let id = MassItemId::from_entity(fresh_entity());
    let item = PlanItem::added(id, PrivateText::from("Item"), sequence).expect("item");
    content.sections.add_item(section, 0, item).expect("added");
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = slot
        .with(|storage| storage.save_mass_plan(plan, content, session, parent))
        .expect("open");
    vcx.foreground_executor().block_test(saved).expect("saved");
}

/// [`week`] with an evening Mass that can be presented as it is.
fn filled(parish: &mut Parish<'_>) -> Week {
    let week = week(parish);
    say(&parish.slot, parish.cx, week.evening, "Amen");
    week
}

fn store(page: &mut Opened<'_>) -> Entity<ReadinessStore> {
    page.shell
        .read_with(page.vcx, |shell, _| shell.readiness().clone())
}

fn hold(page: &mut Opened<'_>, presenting: bool) {
    let store = store(page);
    store.update(page.vcx, |store, cx| store.set_presenting(presenting, cx));
}

/// Waits for the selector to be drawn and says what was asked for if not.
#[track_caller]
fn wait_drawn(page: &mut Opened<'_>, selector: &str) {
    for _ in 0..400 {
        page.vcx.run_until_parked();
        settle(page.vcx);
        if page.present(selector) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("{selector} was never drawn");
}

/// Picks entry `at` of the Readiness filter, which shows `current`.
fn narrow(page: &mut Opened<'_>, current: &str, at: usize) {
    page.click(&format!("button-Readiness: {current}"));
    page.click(&format!("choice-{at}"));
}

/// The list of Masses as it is before any plan is worked out.
fn open_held<'a, T>(
    cx: &'a mut TestAppContext,
    tag: &str,
    seed: impl FnOnce(&mut Parish<'_>) -> T,
) -> (Opened<'a>, T) {
    let mut held = None;
    let arrange = |source: &Source| held = Some(source.hold());
    let (mut page, seeded) = open_unread(cx, tag, arrange, seed);
    // Readiness is held before any row can ask for it.
    hold(&mut page, true);
    drop(held);
    let masses = page.masses();
    wait(page.vcx, |cx| {
        masses.read_with(cx, |masses, cx| {
            *masses.store.read(cx).state() == State::Ready
        })
    });
    settle(page.vcx);
    (page, seeded)
}

fn focus_row(page: &mut Opened<'_>, key: Key) {
    let masses = page.masses();
    page.vcx.update(|window, cx| {
        masses.update(cx, |masses, cx| masses.row_focus(key, cx).focus(window, cx));
    });
    settle(page.vcx);
}

#[gpui::test]
fn focus_moves_to_the_celebration_when_every_row_leaves_the_filter(cx: &mut TestAppContext) {
    let (mut page, week) = open_held(cx, "readiness-leaving", week);
    narrow(&mut page, "Any readiness", 1);
    focus_row(&mut page, Key::Plan(week.early));
    assert_eq!(page.focused(), Some(Key::Plan(week.early)));

    hold(&mut page, false);
    page.wait_checked();

    assert_eq!(page.focused(), Some(Key::Celebration(week.all_saints)));
    page.close();
}

#[gpui::test]
fn focus_is_kept_when_a_row_leaves_under_a_dialog(cx: &mut TestAppContext) {
    let (mut page, week) = open_held(cx, "readiness-covered", week);
    narrow(&mut page, "Any readiness", 1);
    focus_row(&mut page, Key::Plan(week.early));
    let masses = page.masses();
    page.vcx.update(|window, cx| {
        masses.update(cx, |masses, cx| {
            let dialog = Overlay::dialog("Over the list").primary("Done", |_, _| {});
            masses.overlays.open(dialog, window, cx);
        });
    });
    settle(page.vcx);

    hold(&mut page, false);
    page.wait_checked();
    page.press("escape");

    assert_eq!(page.focused(), Some(Key::Celebration(week.all_saints)));
    page.close();
}

#[gpui::test]
fn a_theme_saved_elsewhere_is_seen_on_the_way_back(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "readiness-theme", filled);
    assert!(page.present("readiness-Ready"));

    page.tab(3);
    let black = ordo_black().settings().clone();
    let theme = NewTheme {
        name: "Pale".to_owned(),
        settings: black.with_background(Background::Solid(black.text())),
        background: None,
    };
    let made = page
        .slot
        .with(|storage| storage.create_theme(theme))
        .expect("open");
    let made = page.vcx.foreground_executor().block_test(made);
    let id = made.expect("Theme").theme.id();
    let set = page
        .slot
        .with(|storage| storage.set_default_theme(Some(id)))
        .expect("open");
    page.vcx
        .foreground_executor()
        .block_test(set)
        .expect("default");
    page.tab(0);

    wait_drawn(&mut page, "readiness-Ready with warnings (1)");
    page.close();
}

#[gpui::test]
fn history_says_nothing_of_readiness_on_its_rows_or_pages(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "readiness-history", week);
    page.tab(1);
    page.wait_checked();

    assert!(page.present("mass-row-Thirtieth Sunday-07:00"));
    assert!(!page.present("readiness-Incomplete (1) \u{b7} 1 warning"));
    assert!(!page.present("status-0 of 1 ready"));
    let past = page.group(Tab::History, "Thirtieth Sunday");
    assert_eq!(past.rows[0].standing, None);

    page.choose("the 07:00 Mass of Thirtieth Sunday on Sun 25 Oct 2026", 0);
    wait_drawn(&mut page, "masses-plan");
    assert!(!page.present("readiness-Incomplete (1) \u{b7} 1 warning"));
    page.close();
}

#[gpui::test]
fn the_page_header_holds_its_words_at_200_percent(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "readiness-header", filled);
    page.choose("the 18:00 Mass of All Saints on Sat 31 Oct 2026", 0);
    wait_drawn(&mut page, "masses-plan");
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    page.shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);

    let bounds = page.vcx.debug_bounds("readiness-Ready").expect("words");
    assert!(bounds.right() <= px(1366.0), "cut off");
    page.close();
}

#[gpui::test]
fn rows_and_the_page_say_how_ready_a_mass_is(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "readiness-words", filled);

    assert!(page.present("readiness-Ready"));
    assert!(page.present("readiness-Incomplete (1)"));
    assert!(page.present("status-1 of 3 ready"));

    page.choose("the 18:00 Mass of All Saints on Sat 31 Oct 2026", 0);
    wait_drawn(&mut page, "masses-plan");
    assert!(page.present("readiness-Ready"));
    page.close();
}

#[gpui::test]
fn a_mass_not_worked_out_is_shown_as_checking_and_no_filter_hides_it(cx: &mut TestAppContext) {
    let (mut page, _) = open_held(cx, "readiness-checking", filled);

    assert!(page.present("readiness-Checking readiness"));
    assert!(!page.present("readiness-Ready"));
    let before = page.vcx.debug_bounds(EVENING).expect("row").size.height;
    narrow(&mut page, "Any readiness", 1);
    assert!(page.present(EVENING), "unknown is not hidden by Ready");

    hold(&mut page, false);
    page.wait_checked();
    wait_drawn(&mut page, "readiness-Ready");
    assert!(!page.present("mass-row-All Saints-06:00"));
    let after = page.vcx.debug_bounds(EVENING).expect("row").size.height;
    assert_eq!(before, after, "the row kept its height");

    narrow(&mut page, "Ready", 2);
    assert!(page.present("mass-row-All Saints-06:00"));
    assert!(!page.present(EVENING));
    page.click("masses-clear");
    assert!(page.present(EVENING));
    page.close();
}

#[gpui::test]
fn a_save_is_checked_again_and_past_masses_are_never_measured(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "readiness-save", filled);
    let past = {
        let past = page.group(Tab::History, "Thirtieth Sunday").rows[0].key;
        let Key::Plan(past) = past else {
            panic!("{past:?} is not a plan");
        };
        past
    };
    let store = store(&mut page);
    let measured = store.read_with(page.vcx, |store, _| store.drawn().to_vec());
    assert!(measured.contains(&week.evening), "{measured:?}");
    assert!(!measured.contains(&past), "{measured:?}");

    say(&page.slot.clone(), page.vcx, week.evening, "\u{271D}");
    page.reload();
    wait_drawn(&mut page, "readiness-Ready with warnings (1)");

    page.tab(1);
    page.wait_checked();
    let measured = store.read_with(page.vcx, |store, _| store.drawn().to_vec());
    assert!(!measured.contains(&past), "{measured:?}");
    page.close();
}

#[gpui::test]
fn the_words_stay_on_screen_at_1366_by_768_and_200_percent(cx: &mut TestAppContext) {
    let (page, _) = open(cx, "readiness-large", filled);
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    page.shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);

    for selector in [
        "masses-readiness",
        "readiness-Incomplete (1) \u{b7} 1 warning",
    ] {
        let bounds = page.vcx.debug_bounds(selector);
        let bounds = bounds.unwrap_or_else(|| panic!("{selector} is not drawn"));
        assert!(bounds.right() <= px(1366.0), "{selector} is cut off");
    }
    page.close();
}
