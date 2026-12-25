//! T3.7d acceptance tests for reusing several plans in one step.

mod common;

use common::*;
use domain::identity::Timestamp;
use domain::mass_planning::{
    MassPlanError, MassPlans, NewPlan, NewValue, NotCopied, PlanDetails, PlanRecord, PlanReuse,
    ReuseTarget, Schedule, ScheduleError, Season, TitleCue,
};

const LATER: &str = "2027-02-14";
const EVE: &str = "2027-02-13";

/// Plans 2, 3 and 4 of the Sunday, each with its Choir. Plan 3 has its own
/// title.
fn three_plans() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    for n in [2, 3, 4] {
        from_template(&mut plans, n, &cebuano());
        let details = PlanDetails {
            choir: Some(choir(n)),
            ..PlanDetails::default()
        };
        plans
            .edit_details(plan_id(n), revision(n + 20), details)
            .expect("choir");
    }
    let cue = TitleCue {
        title: Some("Own title".into()),
        ..TitleCue::default()
    };
    plans
        .set_title_cue(plan_id(3), revision(33), cue)
        .expect("title");
    plans
}

fn later(time: &str) -> Schedule {
    schedule(LATER, time, false)
}

/// Reuses plan `source` as plan `n`.
fn reuse(plans: &MassPlans, source: u16, n: u16, schedule: Schedule) -> PlanReuse {
    PlanReuse {
        source: plan_id(source),
        shown: plans.plan(plan_id(source)).expect("source").revision(),
        new: NewPlan {
            choir: NewValue::Keep,
            ..new_plan(n, schedule)
        },
    }
}

fn lent() -> ReuseTarget {
    ReuseTarget::New {
        id: celebration_id(5),
        revision: revision(5),
        details: details(LATER, "First Sunday of Lent", Some(Season::Lent)),
    }
}

#[test]
fn several_plans_go_to_a_new_celebration_as_reusing_each_would_make_them() {
    let mut plans = three_plans();
    let mut one_by_one = plans.clone();
    let asked = [(2, 12, "07:00"), (3, 13, "09:00"), (4, 14, "17:00")]
        .map(|(from, n, time)| reuse(&plans, from, n, later(time)));

    let summaries = plans
        .reuse_together(lent(), asked.to_vec(), source(20_000))
        .expect("reuse");

    let season = Some(Season::Lent);
    one_by_one
        .create_celebration(
            celebration_id(5),
            revision(5),
            details(LATER, "First Sunday of Lent", season),
        )
        .expect("celebration");
    let mut ids = source(20_000);
    for plan in asked {
        one_by_one
            .reuse(plan.source, celebration_id(5), plan.new, &mut ids)
            .expect("reuse one");
    }
    assert_eq!(plans, one_by_one);

    assert_eq!(summaries.len(), 3);
    for (n, summary) in [12, 13, 14].into_iter().zip(&summaries) {
        let item = common::ids(plans.plan(plan_id(n)).expect("made"));
        assert_eq!(summary.copied, 6);
        let made = plans.plan(plan_id(n)).expect("made");
        assert_eq!(made.details().choir, Some(choir(n - 10)));
        // The Gloria's rule names a season, and the season differs.
        let marked = [item[GLORIA], item[FIRST_READING], item[PSALM], item[GOSPEL]];
        assert_eq!(summary.needs_review, marked);
    }
    let left: Vec<_> = summaries.iter().map(|made| &made.not_copied).collect();
    assert_eq!(left, [&vec![], &vec![NotCopied::TitleText], &vec![]]);
}

#[test]
fn a_plan_may_go_to_the_evening_before_an_existing_celebration_when_that_is_confirmed() {
    let mut plans = three_plans();
    plans
        .create_celebration(celebration_id(5), revision(5), details(LATER, "Lent", None))
        .expect("celebration");
    let target = || ReuseTarget::Existing(celebration_id(5));
    let before = plans.clone();
    let unconfirmed = vec![
        reuse(&plans, 2, 12, later("09:00")),
        reuse(&plans, 3, 13, schedule(EVE, "18:00", false)),
    ];
    assert_eq!(
        plans.reuse_together(target(), unconfirmed, source(20_000)),
        Err(MassPlanError::ReuseSchedule {
            source: plan_id(3),
            cause: ScheduleError::PrecedingDayUnconfirmed,
        })
    );
    assert_eq!(plans, before);

    let eve = schedule(EVE, "18:00", true);
    // One source may be used twice.
    let confirmed = vec![
        reuse(&plans, 2, 12, later("09:00")),
        reuse(&plans, 2, 13, eve),
    ];
    plans
        .reuse_together(target(), confirmed, source(20_000))
        .expect("reuse");
    let made = plans.plan(plan_id(13)).expect("made");
    assert_eq!(made.schedule(), eve);
    assert_eq!(made.celebration(), celebration_id(5));
}

#[test]
fn one_plan_that_cannot_be_reused_stops_the_whole_step() {
    let mut plans = three_plans();
    let good = |plans: &MassPlans| reuse(plans, 2, 12, later("07:00"));
    let shown_before = reuse(&plans, 4, 14, later("17:00"));
    plans
        .set_title_cue(plan_id(4), revision(44), TitleCue::default())
        .expect("a change after it was shown");
    let unknown = PlanReuse {
        source: plan_id(9),
        ..good(&plans)
    };
    let same_identity = good(&plans);
    let before = plans.clone();
    for (bad, cause) in [
        (shown_before, MassPlanError::StaleSource(plan_id(4))),
        (unknown, MassPlanError::UnknownPlan(plan_id(9))),
        (same_identity, MassPlanError::DuplicatePlan(plan_id(12))),
    ] {
        let asked = vec![good(&plans), bad];
        assert_eq!(
            plans.reuse_together(lent(), asked, source(20_000)),
            Err(cause)
        );
        assert_eq!(plans, before);
    }
    assert_eq!(
        plans.reuse_together(lent(), Vec::new(), source(20_000)),
        Err(MassPlanError::NothingToReuse)
    );
    assert_eq!(plans, before);
}

#[test]
fn an_archived_plan_can_be_reused_but_not_into_an_archived_or_its_own_celebration() {
    let mut plans = three_plans();
    let at = Timestamp::from_millis(1_800_000_000_000);
    plans.archive_plan(plan_id(2), at).expect("archive");
    let asked = vec![reuse(&plans, 2, 12, later("07:00"))];
    plans
        .reuse_together(lent(), asked, source(20_000))
        .expect("out of the archive");

    let own = vec![reuse(&plans, 3, 13, sunday_morning())];
    assert_eq!(
        plans.reuse_together(
            ReuseTarget::Existing(celebration_id(1)),
            own,
            source(30_000)
        ),
        Err(MassPlanError::SameCelebration)
    );
    plans
        .archive_celebration(celebration_id(5), at)
        .expect("archive");
    let into_archive = vec![reuse(&plans, 3, 13, later("07:00"))];
    assert_eq!(
        plans.reuse_together(
            ReuseTarget::Existing(celebration_id(5)),
            into_archive,
            source(30_000)
        ),
        Err(MassPlanError::Archived(PlanRecord::Celebration(
            celebration_id(5)
        )))
    );
}
