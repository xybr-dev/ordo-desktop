//! T3.7a acceptance tests for the grouping of Upcoming, History and Archive.

mod common;

use common::*;
use domain::identity::Timestamp;
use domain::mass_planning::{CelebrationGroup, MassGroups, MassPlans, Schedule};

/// Today, for every test here.
const TODAY: &str = "2026-12-27";

fn at() -> Timestamp {
    Timestamp::from_millis(1_800_000_000_000)
}

fn add_celebration(plans: &mut MassPlans, n: u16, day: &str, title: &str) {
    plans
        .create_celebration(celebration_id(n), revision(n), details(day, title, None))
        .expect("celebration");
}

fn add_plan(plans: &mut MassPlans, celebration: u16, n: u16, schedule: Schedule) {
    plans
        .create_empty(
            celebration_id(celebration),
            new_plan(n, schedule),
            "Cebuano",
            &parish(),
            source(n * 100),
        )
        .expect("plan");
}

fn group(celebration: u16, plans: &[u16]) -> CelebrationGroup {
    CelebrationGroup {
        celebration: celebration_id(celebration),
        plans: plans.iter().map(|&n| plan_id(n)).collect(),
    }
}

fn grouped(plans: &MassPlans) -> MassGroups {
    plans.grouped(date(TODAY))
}

#[test]
fn a_celebration_is_in_history_only_once_its_date_is_before_today() {
    let mut plans = MassPlans::new();
    add_celebration(&mut plans, 1, "2026-12-26", "Yesterday");
    add_celebration(&mut plans, 2, TODAY, "Today");
    add_celebration(&mut plans, 3, "2026-12-28", "Tomorrow");
    assert_eq!(
        grouped(&plans),
        MassGroups {
            upcoming: vec![group(2, &[]), group(3, &[])],
            history: vec![group(1, &[])],
            archive: vec![],
        }
    );
}

#[test]
fn an_anticipated_plan_of_the_evening_before_stays_with_its_upcoming_celebration() {
    let mut plans = MassPlans::new();
    add_celebration(&mut plans, 1, TODAY, "Holy Family");
    add_plan(&mut plans, 1, 10, schedule("2026-12-26", "18:00", true));
    assert_eq!(grouped(&plans).upcoming, [group(1, &[10])]);
    assert_eq!(grouped(&plans).history, []);
}

#[test]
fn groups_run_by_earliest_start_and_plans_inside_them_by_date_and_time() {
    let mut plans = MassPlans::new();
    // An anticipated plan puts the later Celebration first.
    add_celebration(&mut plans, 1, "2027-01-02", "Earlier date");
    add_plan(&mut plans, 1, 10, schedule("2027-01-02", "09:00", false));
    add_celebration(&mut plans, 2, "2027-01-03", "Later date");
    add_plan(&mut plans, 2, 20, schedule("2027-01-03", "17:00", false));
    add_plan(&mut plans, 2, 21, schedule("2027-01-03", "07:00", false));
    add_plan(&mut plans, 2, 22, schedule("2027-01-02", "06:00", true));
    assert_eq!(
        grouped(&plans).upcoming,
        [group(2, &[22, 21, 20]), group(1, &[10])]
    );
}

#[test]
fn a_celebration_without_plans_takes_the_start_of_its_date_between_two_with_plans() {
    let mut plans = MassPlans::new();
    add_celebration(&mut plans, 1, "2027-01-03", "After");
    add_plan(&mut plans, 1, 10, schedule("2027-01-03", "09:00", false));
    add_celebration(&mut plans, 2, "2027-01-02", "Empty");
    add_celebration(&mut plans, 3, "2027-01-01", "Before");
    add_plan(&mut plans, 3, 30, schedule("2027-01-01", "23:59", false));
    assert_eq!(
        grouped(&plans).upcoming,
        [group(3, &[30]), group(2, &[]), group(1, &[10])]
    );
}

#[test]
fn equal_starts_fall_back_to_date_title_and_identity_and_history_runs_backwards() {
    let mut plans = MassPlans::new();
    // All four start at 18:00 on the second.
    for (celebration, plan, day, title) in [
        (1, 10, "2027-01-03", "Alpha"),
        (2, 20, "2027-01-02", "beta"),
        (3, 30, "2027-01-02", "Alpha"),
        (4, 40, "2027-01-02", "Alpha"),
    ] {
        add_celebration(&mut plans, celebration, day, title);
        let anticipated = day == "2027-01-03";
        add_plan(
            &mut plans,
            celebration,
            plan,
            schedule("2027-01-02", "18:00", anticipated),
        );
    }
    let forwards = [
        group(3, &[30]),
        group(4, &[40]),
        group(2, &[20]),
        group(1, &[10]),
    ];
    assert_eq!(grouped(&plans).upcoming, forwards);
    let mut backwards = forwards.to_vec();
    backwards.reverse();
    assert_eq!(plans.grouped(date("2027-02-01")).history, backwards);
}

#[test]
fn plans_at_the_same_start_keep_identity_order() {
    let mut plans = MassPlans::new();
    add_celebration(&mut plans, 1, TODAY, "Holy Family");
    add_plan(&mut plans, 1, 12, sunday_morning());
    add_plan(&mut plans, 1, 11, sunday_morning());
    assert_eq!(grouped(&plans).upcoming, [group(1, &[11, 12])]);
}

#[test]
fn an_archived_plan_shows_in_archive_while_its_celebration_stays() {
    let mut plans = MassPlans::new();
    add_celebration(&mut plans, 1, TODAY, "Holy Family");
    add_plan(&mut plans, 1, 10, sunday_morning());
    add_plan(&mut plans, 1, 11, schedule(TODAY, "11:00", false));
    plans.archive_plan(plan_id(10), at()).expect("archive");
    let groups = grouped(&plans);
    assert_eq!(groups.upcoming, [group(1, &[11])]);
    assert_eq!(groups.archive, [group(1, &[10])]);

    plans.archive_plan(plan_id(11), at()).expect("archive");
    let groups = grouped(&plans);
    assert_eq!(groups.upcoming, [group(1, &[])]);
    assert_eq!(groups.archive, [group(1, &[10, 11])]);
}

#[test]
fn an_archived_plan_does_not_order_its_celebration_in_upcoming() {
    let mut plans = MassPlans::new();
    add_celebration(&mut plans, 1, "2027-01-02", "First");
    add_celebration(&mut plans, 2, "2027-01-03", "Second");
    add_plan(&mut plans, 2, 20, schedule("2027-01-02", "00:00", true));
    add_plan(&mut plans, 1, 10, schedule("2027-01-02", "09:00", false));
    assert_eq!(grouped(&plans).upcoming, [group(2, &[20]), group(1, &[10])]);
    plans.archive_plan(plan_id(20), at()).expect("archive");
    assert_eq!(grouped(&plans).upcoming, [group(1, &[10]), group(2, &[])]);
}

#[test]
fn an_archived_celebration_appears_once_in_archive_with_all_its_plans() {
    let mut plans = MassPlans::new();
    add_celebration(&mut plans, 1, TODAY, "Holy Family");
    add_plan(&mut plans, 1, 10, sunday_morning());
    add_plan(&mut plans, 1, 11, schedule(TODAY, "07:00", false));
    add_celebration(&mut plans, 2, "2027-01-03", "Epiphany");
    plans.archive_plan(plan_id(10), at()).expect("plan");
    plans
        .archive_celebration(celebration_id(1), at())
        .expect("first");
    plans
        .archive_celebration(celebration_id(2), at())
        .expect("second");
    assert_eq!(
        grouped(&plans),
        MassGroups {
            upcoming: vec![],
            history: vec![],
            // Newest first, as History.
            archive: vec![group(2, &[]), group(1, &[11, 10])],
        }
    );
}
