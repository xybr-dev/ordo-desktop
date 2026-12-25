//! T3.7's E2E: one operator's journey through Masses, checking after each step
//! what is shown and what is stored.

use domain::{
    civil::CivilDate,
    identity::{CelebrationId, MassPlanId, RevisionId},
    mass_planning::CelebrationDetails,
};
use gpui::{ScrollDelta, ScrollWheelEvent, TestAppContext, point, px, size};
use storage::MassPlanContent;

use super::{
    copy::{done, new_celebration},
    forms::{shown, surface, typed, wait_for},
    planner::{revisions, wait_saved},
    *,
};

const SAINTS_TITLE: &str = "All Saints";
const ADVENT: &str = "First Sunday of Advent";
const THIRTIETH: &str = "Thirtieth Sunday";
const TWENTY_NINTH: &str = "Twenty-ninth Sunday";
const SIX: &str = "the 06:00 Mass of All Saints on Sun 1 Nov 2026";
const NINE: &str = "the 09:00 Mass of All Saints on Sun 1 Nov 2026";
const VIGIL: &str = "the 18:00 Mass of All Saints on Sat 31 Oct 2026";
const ANTICIPATE: &str = "button-Anticipated Mass of this Celebration";
/// Each row of All Saints as it is read out, without what follows the Presider.
const ROWS: [&str; 3] = [
    "The 18:00 Mass of All Saints on Sat 31 Oct 2026. Anticipated. Cebuano. No choir. \
     No presider.",
    "The 06:00 Mass of All Saints on Sun 1 Nov 2026. Cebuano. No choir. No presider.",
    "The 09:00 Mass of All Saints on Sun 1 Nov 2026. Cebuano. No choir. No presider.",
];

#[derive(Clone, Debug, PartialEq)]
struct StoredCelebration {
    id: CelebrationId,
    revision: RevisionId,
    revisions: usize,
    archived: bool,
    details: CelebrationDetails,
}

#[derive(Clone, Debug, PartialEq)]
struct StoredPlan {
    id: MassPlanId,
    of: CelebrationId,
    revision: RevisionId,
    revisions: usize,
    archived: bool,
    content: MassPlanContent,
}

/// Everything the parish database holds of Celebrations and Mass plans.
#[derive(Clone, Debug, PartialEq)]
struct Stored {
    celebrations: Vec<StoredCelebration>,
    plans: Vec<StoredPlan>,
}

impl Stored {
    fn celebration(&self, title: &str) -> &StoredCelebration {
        let mut found = self.celebrations.iter();
        found
            .find(|each| each.details.title == title)
            .unwrap_or_else(|| panic!("no stored Celebration {title}"))
    }

    fn plan(&self, id: MassPlanId) -> &StoredPlan {
        let mut found = self.plans.iter();
        found.find(|each| each.id == id).expect("a stored plan")
    }

    fn plans_of(&self, title: &str) -> Vec<&StoredPlan> {
        let of = self.celebration(title).id;
        self.plans.iter().filter(|each| each.of == of).collect()
    }
}

fn stored(page: &mut Opened<'_>) -> Stored {
    let list = page.slot.with(|storage| storage.mass_planning());
    let list = page
        .vcx
        .foreground_executor()
        .block_test(list.expect("open"))
        .expect("list");
    assert!(list.celebrations.damaged.is_empty() && list.plans.damaged.is_empty());
    let mut celebrations = Vec::new();
    for found in list.celebrations.celebrations {
        let found = found.celebration;
        let history = page
            .slot
            .with(|storage| storage.celebration_history(found.id()));
        let history = page
            .vcx
            .foreground_executor()
            .block_test(history.expect("open"));
        celebrations.push(StoredCelebration {
            id: found.id(),
            revision: found.revision(),
            revisions: history.expect("history").len(),
            archived: found.archive_state().is_archived(),
            details: found.details().clone(),
        });
    }
    let mut plans = Vec::new();
    for found in list.plans.plans {
        let found = found.plan;
        plans.push(StoredPlan {
            id: found.id(),
            of: found.celebration(),
            revision: found.revision(),
            revisions: revisions(page, found.id()),
            archived: found.archive_state().is_archived(),
            content: MassPlanContent::from(&found),
        });
    }
    Stored {
        celebrations,
        plans,
    }
}

fn opened(page: &mut Opened<'_>) -> Option<MassPlanId> {
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, _| masses.opened())
}

fn view(page: &mut Opened<'_>) -> Option<&'static str> {
    page.shell
        .read_with(page.vcx, |shell, cx| shell.local_view(cx))
}

fn scrolled(page: &mut Opened<'_>) -> gpui::Point<gpui::Pixels> {
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, _| masses.scroll().handle().offset())
}

/// Toasts go, so that none covers what is pressed next.
fn clear_toasts(page: &mut Opened<'_>) {
    page.vcx.executor().advance_clock(Duration::from_secs(10));
    settle(page.vcx);
}

fn resize(page: &mut Opened<'_>, height: f32) {
    page.vcx.simulate_resize(size(px(1920.0), px(height)));
    settle(page.vcx);
}

/// The test clock reaches Monday 2 November, seen when Ordo gets focus again.
fn pass_the_date(page: &mut Opened<'_>) {
    page.vcx.deactivate_window();
    page.clock.set(moment(11, 2, 8, 0));
    page.vcx.update(|window, _| window.activate_window());
    page.vcx.run_until_parked();
    settle(page.vcx);
    page.wait_checked();
}

/// Presses `button`, fills **Add Mass**, and returns from the planner that the
/// new Mass opens in.
fn add_mass(
    page: &mut Opened<'_>,
    button: &str,
    time: &str,
    evening_before: bool,
    said: &str,
) -> MassPlanId {
    page.click(button);
    typed(page, time);
    shown(page);
    if evening_before {
        page.click("radio-add-mass-date-1");
        page.click(ANTICIPATE);
    }
    page.click("button-Create Mass plan");
    page.wait_toast(&format!("Added {said}."));
    let made = opened(page).expect("the new Mass opens");
    page.click("masses-plan-back");
    clear_toasts(page);
    made
}

/// The rows under `title` read as `expected`, followed by readiness when
/// `ready`, and by nothing when not.
fn rows_read(page: &mut Opened<'_>, tab: Tab, title: &str, expected: &[&str], ready: bool) {
    let rows = page.group(tab, title).rows;
    assert_eq!(rows.len(), expected.len(), "{title}");
    for (row, expected) in rows.iter().zip(expected) {
        let said = row.accessible_name();
        assert_eq!(row.standing.is_some(), ready, "{said}");
        match ready {
            true => assert!(said.starts_with(expected), "{said}"),
            false => assert_eq!(said, *expected),
        }
    }
}

/// A plan's menu entry, by the name of the plan.
fn choose_and_wait(page: &mut Opened<'_>, name: &str, at: usize, said: &str) {
    page.choose(name, at);
    page.wait_toast(&format!("{said} {name}."));
    clear_toasts(page);
}

fn shown_lists(page: &mut Opened<'_>) -> [Vec<Group>; 3] {
    page.wait_checked();
    [Tab::Upcoming, Tab::History, Tab::Archive].map(|tab| page.groups(tab))
}

#[gpui::test]
fn an_operator_plans_looks_back_corrects_archives_and_reuses_masses(cx: &mut TestAppContext) {
    // Two earlier Sundays, so that History has groups to order, fold and scroll.
    let (mut page, ()) = open(cx, "journey", |parish| {
        for (title, date) in [(TWENTY_NINTH, "2026-10-18"), (THIRTIETH, "2026-10-25")] {
            let celebration = parish.celebration(title, date);
            for time in ["06:00", "08:00", "10:00"] {
                parish.plan(&celebration, at(time));
            }
        }
    });
    let seeded = stored(&mut page);

    // An empty Celebration.
    page.click("header-new-celebration");
    typed(&mut page, "1 Nov 2026");
    page.press("tab");
    typed(&mut page, SAINTS_TITLE);
    page.click("button-Do this later");
    page.wait_toast("Saved All Saints.");
    clear_toasts(&mut page);
    assert_eq!(surface(&mut page), None);
    assert_eq!(view(&mut page), Some("Upcoming"));
    assert_eq!(page.titles(Tab::Upcoming), [SAINTS_TITLE]);
    let empty = page.group(Tab::Upcoming, SAINTS_TITLE);
    assert_eq!(
        empty.accessible_name(),
        "All Saints on Sun 1 Nov 2026. 0 Masses."
    );
    assert!(page.present("status-No Mass plans"));
    assert!(page.present("add-first-mass-All Saints"));
    let made = stored(&mut page);
    let saints = made.celebration(SAINTS_TITLE).clone();
    assert_eq!(saints.revisions, 1);
    assert_eq!(
        saints.details.date,
        CivilDate::parse("2026-11-01").expect("date")
    );
    assert!(made.plans_of(SAINTS_TITLE).is_empty());
    assert_eq!(made.plans, seeded.plans);

    // Three Masses, the last made being the evening before.
    let early = add_mass(&mut page, "add-first-mass-All Saints", "6 am", false, SIX);
    let late = add_mass(&mut page, "add-mass-All Saints", "9 am", false, NINE);
    let vigil = add_mass(&mut page, "add-mass-All Saints", "6 pm", true, VIGIL);
    page.wait_checked();
    assert_eq!(page.titles(Tab::Upcoming), [SAINTS_TITLE]);
    assert_eq!(
        page.times(Tab::Upcoming, SAINTS_TITLE),
        ["18:00", "06:00", "09:00"]
    );
    let group = page.group(Tab::Upcoming, SAINTS_TITLE);
    let said = group.accessible_name();
    assert!(
        said.starts_with("All Saints on Sun 1 Nov 2026. 3 Masses."),
        "{said}"
    );
    rows_read(&mut page, Tab::Upcoming, SAINTS_TITLE, &ROWS, true);
    assert!(page.present("chip-Anticipated"));
    let planned = stored(&mut page);
    assert_eq!(planned.celebration(SAINTS_TITLE), &saints);
    assert_eq!(planned.plans_of(SAINTS_TITLE).len(), 3);
    for (id, date, anticipated) in [
        (early, "2026-11-01", false),
        (late, "2026-11-01", false),
        (vigil, "2026-10-31", true),
    ] {
        let plan = planned.plan(id);
        assert_eq!((plan.of, plan.revisions), (saints.id, 1));
        let date = CivilDate::parse(date).expect("date");
        assert_eq!(plan.content.schedule.date, date);
        assert_eq!(plan.content.schedule.anticipated, anticipated);
    }

    // The date passes: the whole group is History, latest first.
    pass_the_date(&mut page);
    assert!(page.titles(Tab::Upcoming).is_empty());
    page.tab(1);
    let history = [SAINTS_TITLE, THIRTIETH, TWENTY_NINTH];
    assert_eq!(page.titles(Tab::History), history);
    assert_eq!(
        page.times(Tab::History, SAINTS_TITLE),
        ["18:00", "06:00", "09:00"]
    );
    let group = page.group(Tab::History, SAINTS_TITLE);
    assert_eq!(
        group.accessible_name(),
        "All Saints on Sun 1 Nov 2026. 3 Masses."
    );
    rows_read(&mut page, Tab::History, SAINTS_TITLE, &ROWS, false);
    assert_eq!(stored(&mut page), planned, "passing a date writes nothing");

    // One is opened from a folded and scrolled list, and is read only.
    page.click("button-Collapse Twenty-ninth Sunday on Sun 18 Oct 2026");
    resize(&mut page, 500.0);
    let row = page.vcx.debug_bounds("mass-row-All Saints-06:00");
    page.vcx.simulate_event(ScrollWheelEvent {
        position: row.expect("drawn").center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
        ..Default::default()
    });
    settle(page.vcx);
    page.click("mass-row-All Saints-06:00");
    let offset = scrolled(&mut page);
    assert!(offset.y < px(0.0), "the list is scrolled");
    page.press("enter");
    assert_eq!(opened(&mut page), Some(early));
    assert!(page.present("masses-plan-past"));
    assert!(!page.present("button-Add"));
    page.click("outline-section-Before Mass");
    page.press("f2");
    assert!(!page.present("outline-name-field"));
    assert_eq!(stored(&mut page), planned, "looking writes nothing");

    // Edit past plan, one edit, saved.
    page.click("button-Edit past plan");
    assert!(!page.present("button-Edit past plan"));
    assert!(page.present("button-Add"));
    page.click("outline-section-Before Mass");
    page.press("f2");
    typed(&mut page, "Gathering");
    page.press("enter");
    wait_saved(&mut page);
    wait_for(&mut page, "outline-section-Gathering");
    let edited = stored(&mut page);
    let plan = edited.plan(early);
    assert_eq!(plan.revisions, 2);
    assert_ne!(plan.revision, planned.plan(early).revision);
    assert_eq!(plan.content.sections.sections()[0].label(), "Gathering");
    for other in planned.plans.iter().filter(|other| other.id != early) {
        assert_eq!(edited.plan(other.id), other);
    }
    assert_eq!(edited.celebrations, planned.celebrations);

    // Back to the same tab, groups, scroll and row.
    page.click("masses-plan-back");
    assert_eq!(opened(&mut page), None);
    assert_eq!(view(&mut page), Some("History"));
    assert_eq!(scrolled(&mut page), offset);
    assert_eq!(page.focused(), Some(Key::Plan(early)));
    assert!(page.present("button-Expand Twenty-ninth Sunday on Sun 18 Oct 2026"));
    assert!(page.present("button-Collapse All Saints on Sun 1 Nov 2026"));
    assert_eq!(page.titles(Tab::History), history);
    resize(&mut page, 1080.0);
    clear_toasts(&mut page);

    // Another is archived and restored.
    choose_and_wait(&mut page, NINE, 3, "Archived");
    assert_eq!(page.times(Tab::History, SAINTS_TITLE), ["18:00", "06:00"]);
    assert_eq!(page.titles(Tab::Archive), [SAINTS_TITLE]);
    assert_eq!(page.times(Tab::Archive, SAINTS_TITLE), ["09:00"]);
    let archived = stored(&mut page);
    let mut expected = edited.clone();
    for plan in expected.plans.iter_mut().filter(|plan| plan.id == late) {
        plan.archived = true;
    }
    assert_eq!(archived, expected, "archiving is not a revision");
    page.tab(2);
    choose_and_wait(&mut page, NINE, 1, "Restored");
    assert!(page.titles(Tab::Archive).is_empty());
    page.tab(1);
    assert_eq!(
        page.times(Tab::History, SAINTS_TITLE),
        ["18:00", "06:00", "09:00"]
    );
    assert_eq!(stored(&mut page), edited);

    // The third is reused under a new Celebration and date.
    page.choose(VIGIL, 1);
    assert_eq!(
        surface(&mut page).as_deref(),
        Some("Reuse for another Celebration")
    );
    new_celebration(&mut page, "29 Nov 2026", ADVENT);
    page.click(ANTICIPATE);
    page.click("button-Reuse 1 plan");
    done(&mut page);
    page.wait_toast("Added the 18:00 Mass of First Sunday of Advent on Sat 28 Nov 2026.");
    let reused = opened(&mut page).expect("the one Mass made opens");
    page.click("masses-plan-back");
    clear_toasts(&mut page);
    page.wait_checked();
    assert_eq!(view(&mut page), Some("Upcoming"));
    assert_eq!(page.titles(Tab::Upcoming), [ADVENT]);
    assert_eq!(page.times(Tab::Upcoming, ADVENT), ["18:00"]);
    rows_read(
        &mut page,
        Tab::Upcoming,
        ADVENT,
        &[
            "The 18:00 Mass of First Sunday of Advent on Sat 28 Nov 2026. Anticipated. \
           Cebuano. No choir. No presider.",
        ],
        true,
    );
    assert_eq!(page.titles(Tab::History), history);
    assert_eq!(
        page.times(Tab::History, SAINTS_TITLE),
        ["18:00", "06:00", "09:00"]
    );
    let after = stored(&mut page);
    let advent = after.celebration(ADVENT);
    assert_eq!(advent.revisions, 1);
    let plan = after.plan(reused);
    assert_eq!((plan.of, plan.revisions), (advent.id, 1));
    assert!(edited.plans.iter().all(|old| old.id != reused));
    let date = CivilDate::parse("2026-11-28").expect("date");
    assert_eq!(plan.content.schedule.date, date);
    assert!(plan.content.schedule.anticipated);
    assert_eq!(plan.content.language, edited.plan(vigil).content.language);
    for old in &edited.plans {
        assert_eq!(after.plan(old.id), old, "the sources are as they were");
    }
    for old in &edited.celebrations {
        assert!(after.celebrations.contains(old));
    }

    // Opened again from disk, the parish is the same.
    let lists = shown_lists(&mut page);
    let dir = page.shut();
    let (mut page, ()) = open_at(cx, dir, |_| {}, |_| {});
    page.wait_ready();
    pass_the_date(&mut page);
    assert_eq!(stored(&mut page), after);
    assert_eq!(shown_lists(&mut page), lists);
    page.close();
}
