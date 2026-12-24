//! T3.6 acceptance tests for Celebration edits and the findings they cause.

mod common;

use common::*;
use domain::mass_planning::{
    CelebrationDetails, Finding, MassPlanError, MassPlans, OnLocalContent, Outcome, Override,
    ScheduleError, Season, TemplateItem, TemplateItemKind,
};

/// Plan 2 with a required Entrance, a Gloria omitted in Lent and a Creed for
/// Sundays only.
fn planned() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    let creed = TemplateItem::new(
        item_id(712),
        "Creed",
        only_on_sundays(),
        TemplateItemKind::Hold,
    )
    .expect("creed");
    let template = template(
        700,
        "English",
        vec![
            song_slot(
                710,
                "Entrance",
                domain::mass_planning::Requirement::Required,
            ),
            song_slot(711, "Gloria", omit_in_lent()),
            creed,
        ],
    );
    from_template(&mut plans, 2, &template);
    plans
}

fn edit(plans: &mut MassPlans, n: u16, day: &str, season: Option<Season>) -> usize {
    plans
        .edit_celebration(
            celebration_id(1),
            revision(n),
            details(day, "Holy Family", season),
        )
        .expect("edit")
        .len()
}

#[test]
fn a_new_plan_reports_only_what_is_left_to_fill() {
    let mut plans = planned();
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    // The Gloria is a conditional slot, included in Christmas.
    assert_eq!(
        plans.findings(plan_id(2)),
        Ok(vec![
            Finding::EmptySlot(item[0]),
            Finding::EmptySlot(item[1])
        ])
    );
    for (n, position) in [(3, 0), (4, 1)] {
        plans
            .choose_arrangement(
                plan_id(2),
                revision(n),
                item[position],
                Some(arrangement(1)),
                OnLocalContent::Refuse,
            )
            .expect("song");
    }
    assert_eq!(plans.findings(plan_id(2)), Ok(vec![]));
}

#[test]
fn an_omitted_slot_is_not_reported_empty() {
    let mut plans = planned();
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    plans
        .set_override(plan_id(2), revision(3), item[0], Some(Override::Omit))
        .expect("omit");
    plans
        .set_override(plan_id(2), revision(4), item[1], Some(Override::Omit))
        .expect("omit");
    assert_eq!(plans.findings(plan_id(2)), Ok(vec![]));
}

#[test]
fn a_celebration_edit_changes_no_plan_and_lists_the_plans_whose_findings_changed() {
    let mut plans = planned();
    plans
        .create_empty(
            celebration_id(1),
            new_plan(3, sunday_morning()),
            "Latin",
            &parish(),
            source(3000),
        )
        .expect("empty");
    let before = plans.clone();

    // A new title and color change no finding.
    let renamed = CelebrationDetails {
        color: Some(domain::mass_planning::LiturgicalColor::White),
        ..details(SUNDAY, "Renamed", Some(Season::Christmas))
    };
    assert_eq!(
        plans.edit_celebration(celebration_id(1), revision(10), renamed),
        Ok(vec![])
    );
    // Lent turns only the Gloria rule around.
    assert_eq!(
        plans.edit_celebration(
            celebration_id(1),
            revision(11),
            details(SUNDAY, "Renamed", Some(Season::Lent))
        ),
        Ok(vec![plan_id(2)])
    );
    // A later date affects both schedules.
    assert_eq!(
        plans.edit_celebration(
            celebration_id(1),
            revision(12),
            details("2027-01-03", "Renamed", Some(Season::Lent))
        ),
        Ok(vec![plan_id(2), plan_id(3)])
    );
    for n in [2, 3] {
        assert_eq!(plans.plan(plan_id(n)), before.plan(plan_id(n)));
    }
}

#[test]
fn a_schedule_that_no_longer_fits_is_reported() {
    let mut plans = planned();
    for (n, day, error) in [
        (10, "2026-12-28", ScheduleError::PrecedingDayUnconfirmed),
        (11, "2027-01-10", ScheduleError::OtherDay),
    ] {
        edit(&mut plans, n, day, Some(Season::Christmas));
        let findings = plans.findings(plan_id(2)).expect("findings");
        assert_eq!(findings[0], Finding::ScheduleMismatch(error));
    }
}

#[test]
fn a_conditional_slot_that_is_included_is_reported_empty_and_an_optional_one_is_not() {
    let mut plans = plans_with_a_sunday();
    let template = template(
        700,
        "English",
        vec![
            song_slot(
                710,
                "Communion",
                domain::mass_planning::Requirement::Optional,
            ),
            song_slot(711, "Gloria", omit_in_lent()),
        ],
    );
    from_template(&mut plans, 2, &template);
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    assert_eq!(
        plans.findings(plan_id(2)),
        Ok(vec![Finding::EmptySlot(item[1])])
    );
    plans
        .set_override(plan_id(2), revision(3), item[0], Some(Override::Include))
        .expect("include");
    assert_eq!(
        plans.findings(plan_id(2)),
        Ok(vec![Finding::EmptySlot(item[1])])
    );
}

#[test]
fn a_celebration_moved_a_day_earlier_reports_its_anticipated_plan_as_on_the_day() {
    let mut plans = planned();
    plans
        .reschedule(plan_id(2), revision(3), schedule(SATURDAY, "18:00", true))
        .expect("anticipated");
    edit(&mut plans, 10, SATURDAY, Some(Season::Christmas));
    assert_eq!(
        plans.findings(plan_id(2)).expect("findings")[0],
        Finding::ScheduleMismatch(ScheduleError::AnticipatedOnTheDay)
    );
}

#[test]
fn a_season_change_keeps_the_override_until_the_new_result_is_accepted() {
    let mut plans = planned();
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    plans
        .set_override(plan_id(2), revision(3), item[1], Some(Override::Include))
        .expect("override");
    let before = plans.clone();
    assert_eq!(
        plans.accept_rule_result(plan_id(2), revision(4), item[1]),
        Err(MassPlanError::NoNewResult)
    );
    assert_eq!(
        plans.accept_rule_results(plan_id(2), revision(4)),
        Err(MassPlanError::NoNewResult)
    );
    assert_eq!(plans, before);

    edit(&mut plans, 10, SUNDAY, Some(Season::Lent));
    let changed = |plans: &MassPlans| {
        plans
            .findings(plan_id(2))
            .expect("findings")
            .into_iter()
            .filter_map(|finding| match finding {
                Finding::RuleChanged { item, now } => Some((item, now.outcome)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(changed(&plans), [(item[1], Outcome::Omitted)]);
    plans
        .accept_rule_result(plan_id(2), revision(4), item[1])
        .expect("accept");
    assert_eq!(changed(&plans), []);
    let gloria = items(plans.plan(plan_id(2)).expect("plan"))[1].inclusion();
    assert_eq!(gloria.automatic().outcome, Outcome::Omitted);
    assert_eq!(gloria.operator(), Some(Override::Include));
    assert_eq!(gloria.effective(), Outcome::Included);
}

#[test]
fn missing_values_leave_items_unresolved_and_all_new_results_are_accepted_at_once() {
    let mut plans = planned();
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    // A Monday with no kind of day and no season.
    edit(&mut plans, 10, "2026-12-28", None);
    let findings = plans.findings(plan_id(2)).expect("findings");
    let turned = findings
        .iter()
        .filter(|finding| matches!(finding, Finding::RuleChanged { .. }))
        .count();
    assert_eq!(turned, 2);
    assert!(!findings.contains(&Finding::Unresolved(item[1])));

    plans
        .accept_rule_results(plan_id(2), revision(3))
        .expect("accept");
    let findings = plans.findings(plan_id(2)).expect("findings");
    assert!(findings.contains(&Finding::Unresolved(item[1])));
    assert!(findings.contains(&Finding::Unresolved(item[2])));
    assert!(
        !findings
            .iter()
            .any(|finding| matches!(finding, Finding::RuleChanged { .. }))
    );
}

#[test]
fn a_review_mark_is_a_finding() {
    let mut plans = planned();
    plans
        .create_celebration(
            celebration_id(5),
            revision(5),
            details("2027-02-14", "Lent", Some(Season::Lent)),
        )
        .expect("celebration");
    plans
        .reuse(
            plan_id(2),
            celebration_id(5),
            new_plan(3, schedule("2027-02-14", "09:00", false)),
            source(3000),
        )
        .expect("reuse");
    let item = ids(plans.plan(plan_id(3)).expect("plan"));
    assert!(
        plans
            .findings(plan_id(3))
            .expect("findings")
            .contains(&Finding::NeedsReview(item[1]))
    );
}
