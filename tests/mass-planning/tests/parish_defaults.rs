//! T3.10a acceptance tests for the Parish's Regular Presiders and defaults.

mod common;

use common::*;
use domain::mass_planning::{MassDefaults, MassDefaultsError, NewText, ParishDefaults};

fn defaults_of(names: &[&str]) -> MassDefaults {
    let mut defaults = MassDefaults::default();
    for name in names {
        defaults.add_presider(name).expect("add");
    }
    defaults
}

#[test]
fn presiders_are_trimmed_and_kept_in_the_order_given() {
    let defaults = defaults_of(&["  Fr. Ramon ", "Fr. Jun"]);
    assert_eq!(defaults.presiders(), ["Fr. Ramon", "Fr. Jun"]);
    assert_eq!(defaults.default_presider(), None);
    assert_eq!(defaults.location(), None);
    assert_eq!(defaults.for_new_plans(), ParishDefaults::default());
}

#[test]
fn a_blank_name_and_a_name_listed_twice_in_any_case_are_refused() {
    let mut defaults = defaults_of(&["Fr. Peña"]);
    let before = defaults.clone();
    assert_eq!(
        defaults.add_presider("  "),
        Err(MassDefaultsError::BlankName)
    );
    assert_eq!(
        defaults.add_presider(" FR. PEÑA "),
        Err(MassDefaultsError::DuplicateName)
    );
    assert_eq!(
        defaults.set_location(Some(" \t")),
        Err(MassDefaultsError::BlankName)
    );
    assert_eq!(defaults, before);
}

#[test]
fn the_default_presider_follows_its_name_when_presiders_are_moved_or_removed() {
    let mut defaults = defaults_of(&["A", "B", "C"]);
    defaults.choose_default(Some(1)).expect("choose");

    defaults.move_presider(1, 2).expect("move");
    assert_eq!(defaults.presiders(), ["A", "C", "B"]);
    assert_eq!(defaults.default_presider(), Some("B"));

    defaults.move_presider(0, 2).expect("move");
    assert_eq!(defaults.presiders(), ["C", "B", "A"]);
    assert_eq!(defaults.default_presider(), Some("B"));

    defaults.remove_presider(0).expect("remove");
    assert_eq!(defaults.default_presider(), Some("B"));

    defaults.remove_presider(0).expect("remove the default");
    assert_eq!(defaults.presiders(), ["A"]);
    assert_eq!(defaults.default_presider(), None);
}

#[test]
fn the_default_is_cleared_and_a_presider_that_is_not_listed_is_refused() {
    let mut defaults = defaults_of(&["A"]);
    defaults.choose_default(Some(0)).expect("choose");
    let before = defaults.clone();
    let unknown = Err(MassDefaultsError::UnknownPresider);
    assert_eq!(defaults.choose_default(Some(1)), unknown);
    assert_eq!(defaults.remove_presider(1), unknown);
    assert_eq!(defaults.move_presider(0, 1), unknown);
    assert_eq!(defaults.move_presider(1, 0), unknown);
    assert_eq!(defaults, before);
    defaults.choose_default(None).expect("clear");
    assert_eq!(defaults.default_presider(), None);
}

#[test]
fn a_renamed_presider_keeps_its_place_and_stays_the_default() {
    let mut defaults = defaults_of(&["A", "B", "C"]);
    defaults.choose_default(Some(1)).expect("choose");
    defaults.rename_presider(1, "  Bee ").expect("rename");
    assert_eq!(defaults.presiders(), ["A", "Bee", "C"]);
    assert_eq!(defaults.default_presider(), Some("Bee"));
    defaults.rename_presider(1, "BEE").expect("another case");
    assert_eq!(defaults.default_presider(), Some("BEE"));

    let before = defaults.clone();
    assert_eq!(
        defaults.rename_presider(1, " "),
        Err(MassDefaultsError::BlankName)
    );
    assert_eq!(
        defaults.rename_presider(1, "c"),
        Err(MassDefaultsError::DuplicateName)
    );
    assert_eq!(
        defaults.rename_presider(3, "D"),
        Err(MassDefaultsError::UnknownPresider)
    );
    assert_eq!(defaults, before);
}

#[test]
fn a_new_plan_starts_with_the_default_presider_and_location() {
    let mut defaults = defaults_of(&["A", "B"]);
    defaults.choose_default(Some(1)).expect("choose");
    defaults.set_location(Some(" Main church ")).expect("set");
    assert_eq!(
        defaults.for_new_plans(),
        ParishDefaults {
            presider: Some("B".into()),
            location: Some("Main church".into()),
        }
    );
    defaults.set_location(None).expect("clear");
    assert_eq!(defaults.location(), None);
}

#[test]
fn suggestions_list_the_parish_names_first_and_then_those_used_newest_first() {
    let mut plans = plans_with_a_sunday();
    let used = [
        (2, "07:00", "Fr. Old", "Chapel"),
        (3, "09:00", "Bishop Cruz", "Main church"),
        (4, "08:00", "fr. ramon", "Gym"),
        (5, "06:00", "FR. OLD", "chapel"),
    ];
    for (n, time, presider, location) in used {
        let mut new = new_plan(n, schedule(SUNDAY, time, false));
        new.presider = NewText::Set(Some(presider.into()));
        new.location = NewText::Set(Some(location.into()));
        plans
            .create_empty(
                celebration_id(1),
                new,
                "Latin",
                &ParishDefaults::default(),
                source(n * 100),
            )
            .expect("plan");
    }
    let mut defaults = defaults_of(&["Fr. Jun", "Fr. Ramon"]);
    defaults.set_location(Some("Main Church")).expect("set");

    let suggested = plans.suggested_names(&defaults);

    assert_eq!(
        suggested.presiders,
        ["Fr. Jun", "Fr. Ramon", "Bishop Cruz", "Fr. Old"]
    );
    assert_eq!(suggested.locations, ["Main Church", "Gym", "Chapel"]);
}
