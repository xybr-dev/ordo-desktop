//! T3.7a acceptance tests for archive, restore and permanent delete of
//! Celebrations and Mass plans.

mod common;

use common::*;
use domain::identity::{MassPlanId, Timestamp};
use domain::mass_planning::{
    HeaderChoice, HydrateCelebration, HydratePlan, HydrateReservedPlan, MassPlanError, MassPlans,
    OnLocalContent, PlanDetails, PlanRecord, Season, TitleCue,
};
use domain::mass_sections::SectionPlacement;
use domain::song_library::ArchiveState;

fn at() -> Timestamp {
    Timestamp::from_millis(1_800_000_000_000)
}

fn celebration() -> PlanRecord {
    PlanRecord::Celebration(celebration_id(1))
}

fn plan(n: u16) -> PlanRecord {
    PlanRecord::Plan(plan_id(n))
}

/// Plans 2 and 3 of the Sunday.
fn two_plans() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    from_template(&mut plans, 3, &cebuano());
    plans
}

fn add_celebration(plans: &mut MassPlans, n: u16) {
    plans
        .create_celebration(
            celebration_id(n),
            revision(n),
            details("2027-01-03", "Epiphany", None),
        )
        .expect("celebration");
}

fn state_of(plans: &MassPlans, id: MassPlanId) -> ArchiveState {
    plans.plan(id).expect("plan").archive_state()
}

/// Every edit of plan 2, none of which may succeed.
fn edits_of_plan_2(plans: &mut MassPlans) -> Vec<Result<(), MassPlanError>> {
    let id = plan_id(2);
    let item = ids(plans.plan(id).expect("plan"));
    let section = plans.plan(id).expect("plan").sections().sections()[0].id();
    vec![
        plans.reschedule(id, revision(50), sunday_morning()),
        plans.edit_details(id, revision(50), PlanDetails::default()),
        plans.set_title_cue(id, revision(50), TitleCue::default()),
        plans.choose_arrangement(
            id,
            revision(50),
            item[ENTRANCE],
            Some(arrangement(1)),
            OnLocalContent::Refuse,
        ),
        plans.set_item_theme(id, revision(50), item[KYRIE], None),
        plans.set_override(id, revision(50), item[GLORIA], None),
        plans.edit_sections(id, revision(50), &latest(), |sections| {
            sections.add_section(SectionPlacement::Below(section), section_id(70), "Extra")
        }),
        plans.clear_review(id, revision(50), item[GOSPEL]),
        plans.accept_rule_results(id, revision(50)),
        plans.set_header_choice(id, revision(50), item[KYRIE], HeaderChoice::Hide),
        plans.clear_reading_reviews(id, revision(50), &[]),
        plans.accept_rule_result(id, revision(50), item[GLORIA]),
    ]
}

#[test]
fn an_archived_plan_refuses_every_edit_until_it_is_restored() {
    let mut plans = two_plans();
    plans.archive_plan(plan_id(2), at()).expect("archive");
    assert_eq!(state_of(&plans, plan_id(2)), ArchiveState::Archived(at()));
    let before = plans.clone();
    for result in edits_of_plan_2(&mut plans) {
        assert_eq!(result, Err(MassPlanError::Archived(plan(2))));
    }
    assert_eq!(plans, before);

    plans.unarchive_plan(plan_id(2)).expect("restore");
    assert_eq!(state_of(&plans, plan_id(2)), ArchiveState::Active);
    plans
        .reschedule(plan_id(2), revision(50), sunday_morning())
        .expect("edit again");
}

#[test]
fn a_plan_of_an_archived_celebration_refuses_every_edit_and_no_plan_can_be_added() {
    let mut plans = two_plans();
    add_celebration(&mut plans, 4);
    plans
        .archive_celebration(celebration_id(1), at())
        .expect("archive");
    let before = plans.clone();
    let refused = MassPlanError::Archived(celebration());
    for result in edits_of_plan_2(&mut plans) {
        assert_eq!(result, Err(refused.clone()));
    }
    assert_eq!(
        plans.edit_celebration(
            celebration_id(1),
            revision(50),
            details(SUNDAY, "Other", None)
        ),
        Err(refused.clone())
    );
    let empty = plans.create_empty(
        celebration_id(1),
        new_plan(9, sunday_morning()),
        "Cebuano",
        &parish(),
        source(9000),
    );
    assert_eq!(empty.map(|_| ()), Err(refused.clone()));
    let copied = plans.create_from_template(
        celebration_id(1),
        new_plan(9, sunday_morning()),
        &cebuano(),
        &parish(),
        &latest(),
        source(9000),
    );
    assert_eq!(copied.map(|_| ()), Err(refused.clone()));
    let duplicate = plans.duplicate(plan_id(2), new_plan(9, sunday_morning()), source(9000));
    assert_eq!(duplicate.map(|_| ()), Err(refused.clone()));
    let derivation = plans
        .derive(plan_id(2), &english(), |_, _| true, &latest(), source(9000))
        .expect("derive only reads");
    let derived = plans.create_derived(&derivation, new_plan(9, sunday_morning()));
    assert_eq!(derived.map(|_| ()), Err(refused));
    assert_eq!(plans, before);
}

#[test]
fn reuse_and_duplicate_may_read_an_archived_plan_and_archived_celebration() {
    let mut plans = two_plans();
    add_celebration(&mut plans, 4);
    plans.archive_plan(plan_id(2), at()).expect("archive");
    let copy = plans
        .duplicate(plan_id(2), new_plan(9, sunday_morning()), source(9000))
        .expect("duplicate");
    assert_eq!(copy.archive_state(), ArchiveState::Active);

    plans
        .archive_celebration(celebration_id(1), at())
        .expect("archive");
    let later = schedule("2027-01-03", "09:00", false);
    plans
        .reuse(
            plan_id(2),
            celebration_id(4),
            new_plan(10, later),
            source(10_000),
        )
        .expect("reuse out of the archive");
    plans
        .archive_celebration(celebration_id(4), at())
        .expect("archive target");
    let refused = plans.reuse(
        plan_id(2),
        celebration_id(4),
        new_plan(11, later),
        source(11_000),
    );
    assert_eq!(
        refused.map(|_| ()),
        Err(MassPlanError::Archived(PlanRecord::Celebration(
            celebration_id(4)
        )))
    );
}

#[test]
fn archiving_changes_no_revision_and_refuses_to_happen_twice() {
    let mut plans = two_plans();
    assert_eq!(
        plans.unarchive_plan(plan_id(2)),
        Err(MassPlanError::NotArchived(plan(2)))
    );
    assert_eq!(
        plans.unarchive_celebration(celebration_id(1)),
        Err(MassPlanError::NotArchived(celebration()))
    );
    plans.archive_plan(plan_id(2), at()).expect("plan");
    plans
        .archive_celebration(celebration_id(1), at())
        .expect("celebration");
    assert_eq!(
        plans.archive_plan(plan_id(2), at()),
        Err(MassPlanError::AlreadyArchived(plan(2)))
    );
    assert_eq!(
        plans.archive_celebration(celebration_id(1), at()),
        Err(MassPlanError::AlreadyArchived(celebration()))
    );
    assert_eq!(
        plans.plan(plan_id(2)).expect("plan").revision(),
        revision(2)
    );
    assert_eq!(
        plans.archive_plan(plan_id(9), at()),
        Err(MassPlanError::UnknownPlan(plan_id(9)))
    );
}

#[test]
fn an_archived_celebration_restored_leaves_a_plan_archived_on_its_own() {
    let mut plans = two_plans();
    plans.archive_plan(plan_id(2), at()).expect("plan");
    plans
        .archive_celebration(celebration_id(1), at())
        .expect("celebration");
    plans
        .unarchive_celebration(celebration_id(1))
        .expect("restore");
    assert_eq!(state_of(&plans, plan_id(2)), ArchiveState::Archived(at()));
    assert_eq!(state_of(&plans, plan_id(3)), ArchiveState::Active);
}

#[test]
fn a_celebration_with_an_archived_plan_can_be_edited_without_changing_a_plan() {
    let mut plans = two_plans();
    plans.archive_plan(plan_id(2), at()).expect("archive");
    let before: Vec<_> = plans.plans().cloned().collect();
    plans
        .edit_celebration(
            celebration_id(1),
            revision(50),
            details(SUNDAY, "Renamed", None),
        )
        .expect("edit");
    assert_eq!(plans.plans().cloned().collect::<Vec<_>>(), before);
}

#[test]
fn only_an_archived_plan_or_a_plan_of_an_archived_celebration_is_deleted() {
    let mut plans = two_plans();
    let before = plans.clone();
    assert_eq!(
        plans.delete_plan(plan_id(2)),
        Err(MassPlanError::NotArchived(plan(2)))
    );
    assert_eq!(plans, before);

    plans.archive_plan(plan_id(2), at()).expect("archive");
    plans.delete_plan(plan_id(2)).expect("delete");
    assert_eq!(
        plans.plan(plan_id(2)),
        Err(MassPlanError::UnknownPlan(plan_id(2)))
    );
    plans
        .archive_celebration(celebration_id(1), at())
        .expect("archive");
    plans.delete_plan(plan_id(3)).expect("delete through it");
}

#[test]
fn a_celebration_is_deleted_only_when_archived_and_empty() {
    let mut plans = two_plans();
    assert_eq!(
        plans.delete_celebration(celebration_id(1)),
        Err(MassPlanError::NotArchived(celebration()))
    );
    plans
        .archive_celebration(celebration_id(1), at())
        .expect("archive");
    assert_eq!(
        plans.delete_celebration(celebration_id(1)),
        Err(MassPlanError::CelebrationHasPlans(celebration_id(1)))
    );
    plans.delete_plan(plan_id(2)).expect("plan");
    plans.delete_plan(plan_id(3)).expect("plan");
    plans.delete_celebration(celebration_id(1)).expect("delete");
    assert_eq!(plans, MassPlans::new());
}

#[test]
fn a_deleted_plan_frees_its_identities_and_another_keeps_its_own() {
    let mut plans = two_plans();
    let kept = plans.plan(plan_id(3)).expect("plan").clone();
    let gone = plans.plan(plan_id(2)).expect("plan").clone();
    plans.archive_plan(plan_id(2), at()).expect("archive");
    plans.delete_plan(plan_id(2)).expect("delete");
    assert_eq!(plans.plan(plan_id(3)), Ok(&kept));
    // The deleted plan's identities can be used again.
    plans
        .create_from_template(
            celebration_id(1),
            new_plan(2, sunday_morning()),
            &cebuano(),
            &parish(),
            &latest(),
            source(2000),
        )
        .expect("same identities");
    assert_eq!(plans.plan(plan_id(2)), Ok(&gone));
    // The other plan's cannot.
    let taken = plans.create_from_template(
        celebration_id(1),
        new_plan(9, sunday_morning()),
        &cebuano(),
        &parish(),
        &latest(),
        source(3000),
    );
    assert!(matches!(taken, Err(MassPlanError::Section(_))));
}

#[test]
fn a_stored_archive_state_is_rebuilt() {
    let mut plans = two_plans();
    plans.archive_plan(plan_id(2), at()).expect("plan");
    plans
        .archive_celebration(celebration_id(1), at())
        .expect("celebration");
    let rebuilt = MassPlans::hydrate(
        plans.celebrations().map(HydrateCelebration::from).collect(),
        plans.plans().map(HydratePlan::from).collect(),
        Vec::<HydrateReservedPlan>::new(),
    );
    assert_eq!(rebuilt, Ok(plans));
}

#[test]
fn a_celebration_edit_does_not_list_an_archived_plan_as_needing_a_check() {
    let mut plans = two_plans();
    plans.archive_plan(plan_id(2), at()).expect("archive");
    let changed = plans
        .edit_celebration(
            celebration_id(1),
            revision(50),
            details(SUNDAY, "Holy Family", Some(Season::Lent)),
        )
        .expect("edit");
    assert_eq!(changed, [plan_id(3)]);
}
