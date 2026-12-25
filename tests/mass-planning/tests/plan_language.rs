//! T3.10 acceptance tests for changing the language of a Mass plan.

mod common;

use common::*;
use domain::identity::Timestamp;
use domain::mass_planning::{HydratePlan, MassPlanError, PlanRecord};

#[test]
fn another_language_changes_nothing_else_in_the_plan() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    from_template(&mut plans, 3, &cebuano());
    let before = plans.clone();
    // Spelled as an operator may type it.
    plans
        .change_language(plan_id(2), revision(20), " english ")
        .expect("change");

    let plan = plans.plan(plan_id(2)).expect("plan");
    assert_eq!(plan.language(), "English");
    assert_eq!(
        plan.details().response_header.as_deref(),
        Some("Cebuano response")
    );
    let expected = HydratePlan {
        language: "English".to_owned(),
        revision: revision(20),
        ..HydratePlan::from(before.plan(plan_id(2)).expect("before"))
    };
    assert_eq!(HydratePlan::from(plan), expected);
    assert_eq!(plans.plan(plan_id(3)), before.plan(plan_id(3)));
}

#[test]
fn the_same_language_makes_no_revision() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let before = plans.clone();
    plans
        .change_language(plan_id(2), revision(20), "cebuano")
        .expect("nothing to do");
    assert_eq!(plans, before);
}

#[test]
fn a_plan_in_a_changed_language_is_duplicated_in_the_one_it_has_now() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    plans
        .change_language(plan_id(2), revision(20), "English")
        .expect("change");
    let derive = |template| {
        plans
            .derive(plan_id(2), &template, |_, _| true, &latest(), source(9000))
            .map(|_| ())
    };
    assert_eq!(derive(english()), Err(MassPlanError::SameLanguageTemplate));
    assert_eq!(derive(cebuano()), Ok(()));
}

#[test]
fn an_unlisted_language_and_an_archived_plan_are_refused() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let before = plans.clone();
    assert_eq!(
        plans.change_language(plan_id(2), revision(20), "Klingon"),
        Err(MassPlanError::UnlistedLanguage("Klingon".to_owned()))
    );
    assert_eq!(plans, before);
    let at = Timestamp::from_millis(1_800_000_000_000);
    plans.archive_plan(plan_id(2), at).expect("archive");
    assert_eq!(
        plans.change_language(plan_id(2), revision(20), "English"),
        Err(MassPlanError::Archived(PlanRecord::Plan(plan_id(2))))
    );
}
