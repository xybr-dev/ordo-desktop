//! T3.6 acceptance tests for rebuilding stored Celebrations and Mass plans.

mod common;

use common::*;
use domain::identity::MassPlanId;
use domain::mass_planning::{
    HydrateCelebration, HydratePlan, HydrateReservedPlan, MassPlanError, MassPlans, OnLocalContent,
    PlanField, PlanHydrationError, PlanRecord,
};
use domain::mass_sections::{SectionError, SectionPlacement};

fn library() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    plans
        .choose_arrangement(
            plan_id(2),
            revision(3),
            item[ENTRANCE],
            Some(arrangement(1)),
            OnLocalContent::Refuse,
        )
        .expect("song");
    plans
}

fn stored(plans: &MassPlans) -> (Vec<HydrateCelebration>, Vec<HydratePlan>) {
    (
        plans.celebrations().map(HydrateCelebration::from).collect(),
        plans.plans().map(HydratePlan::from).collect(),
    )
}

#[test]
fn stored_celebrations_and_plans_rebuild_the_same_library() {
    let mut plans = library();
    // A schedule that no longer fits its Celebration is still a valid plan.
    plans
        .edit_celebration(
            celebration_id(1),
            revision(9),
            details("2027-05-05", "Moved", None),
        )
        .expect("edit");
    let (celebrations, stored_plans) = stored(&plans);
    let rebuilt = MassPlans::hydrate(celebrations, stored_plans, vec![]);
    assert_eq!(rebuilt, Ok(plans));
}

#[test]
fn reserved_identities_stay_with_their_plan() {
    let mut plans = library();
    let full = ids(plans.plan(plan_id(2)).expect("plan"));
    let section = plans.plan(plan_id(2)).expect("plan").sections().sections()[0].id();
    plans
        .edit_sections(plan_id(2), revision(4), &latest(), |sections| {
            sections.remove_item(full[KYRIE]).map(|_| ())
        })
        .expect("remove");
    let (celebrations, stored_plans) = stored(&plans);
    let reserved = vec![HydrateReservedPlan {
        plan: plan_id(2),
        sections: vec![section],
        items: full,
    }];
    let rebuilt = MassPlans::hydrate(celebrations, stored_plans, reserved);
    assert_eq!(rebuilt, Ok(plans));
}

#[test]
fn an_identity_reserved_by_two_plans_is_refused() {
    let plans = library();
    let (celebrations, stored_plans) = stored(&plans);
    let reserve = |n| HydrateReservedPlan {
        plan: plan_id(n),
        sections: vec![],
        items: vec![item_id(70)],
    };
    assert_eq!(
        MassPlans::hydrate(celebrations, stored_plans, vec![reserve(8), reserve(9)]).map(|_| ()),
        Err(PlanHydrationError {
            record: PlanRecord::Plan(plan_id(9)),
            cause: MassPlanError::Section(SectionError::DuplicateItem(item_id(70))),
        })
    );
}

#[test]
fn an_absent_plan_keeps_its_reserved_identities() {
    let plans = library();
    let (celebrations, stored_plans) = stored(&plans);
    let reserved = vec![HydrateReservedPlan {
        plan: plan_id(9),
        sections: vec![section_id(70)],
        items: vec![],
    }];
    let mut rebuilt = MassPlans::hydrate(celebrations, stored_plans, reserved).expect("library");
    let section = rebuilt
        .plan(plan_id(2))
        .expect("plan")
        .sections()
        .sections()[0]
        .id();
    assert_eq!(
        rebuilt.edit_sections(plan_id(2), revision(4), &latest(), |sections| {
            sections.add_section(SectionPlacement::Below(section), section_id(70), "Extra")
        }),
        Err(MassPlanError::Section(SectionError::DuplicateSection(
            section_id(70)
        )))
    );
}

#[test]
fn a_stored_plan_that_breaks_a_rule_is_named() {
    let plans = library();
    let refused = |change: fn(&mut HydratePlan)| {
        let (celebrations, mut stored_plans) = stored(&plans);
        change(&mut stored_plans[0]);
        MassPlans::hydrate(celebrations, stored_plans, vec![]).map(|_| ())
    };
    let breach = |id: MassPlanId, cause| {
        Err(PlanHydrationError {
            record: PlanRecord::Plan(id),
            cause,
        })
    };
    assert_eq!(
        refused(|plan| plan.celebration = celebration_id(9)),
        breach(
            plan_id(2),
            MassPlanError::UnknownCelebration(celebration_id(9))
        )
    );
    assert_eq!(
        refused(|plan| plan.language = "Elvish".into()),
        breach(plan_id(2), MassPlanError::UnlistedLanguage("Elvish".into()))
    );
    assert_eq!(
        refused(|plan| plan.details.notes = Some(" ".into())),
        breach(plan_id(2), MassPlanError::BlankField(PlanField::Notes))
    );
    assert_eq!(
        refused(|plan| plan.title_cue.title = Some(" ".into())),
        breach(plan_id(2), MassPlanError::BlankField(PlanField::CueTitle))
    );

    let (celebrations, stored_plans) = stored(&plans);
    let twice = vec![stored_plans[0].clone(), stored_plans[0].clone()];
    assert_eq!(
        MassPlans::hydrate(celebrations.clone(), twice, vec![]).map(|_| ()),
        breach(plan_id(2), MassPlanError::DuplicatePlan(plan_id(2)))
    );
    let mut other = stored_plans[0].clone();
    other.id = plan_id(3);
    let shared = vec![stored_plans[0].clone(), other];
    assert!(matches!(
        MassPlans::hydrate(celebrations, shared, vec![]),
        Err(PlanHydrationError {
            record: PlanRecord::Plan(id),
            cause: MassPlanError::Section(SectionError::DuplicateSection(_)),
        }) if id == plan_id(3)
    ));
}

#[test]
fn a_stored_celebration_that_breaks_a_rule_is_named() {
    let plans = library();
    let (mut celebrations, stored_plans) = stored(&plans);
    celebrations[0].details.title = " ".into();
    assert_eq!(
        MassPlans::hydrate(celebrations, stored_plans, vec![]).map(|_| ()),
        Err(PlanHydrationError {
            record: PlanRecord::Celebration(celebration_id(1)),
            cause: MassPlanError::BlankTitle,
        })
    );
}

#[test]
fn a_stored_item_can_be_rebuilt_from_its_public_parts() {
    use domain::mass_planning::{ItemContent, PlanItem, PlanItemParts, Requirement};
    let plans = library();
    let plan = plans.plan(plan_id(2)).expect("plan");
    for item in items(plan) {
        assert_eq!(PlanItem::restore(item.parts().clone()), Ok(item.clone()));
    }
    let kyrie = items(plan)[KYRIE].parts();
    // A response is never merely required, and a Song is never always there.
    for (requirement, content) in [
        (Requirement::Required, kyrie.content.clone()),
        (Requirement::Always, ItemContent::Song(Default::default())),
    ] {
        let wrong = PlanItemParts {
            requirement,
            content,
            ..kyrie.clone()
        };
        assert_eq!(
            PlanItem::restore(wrong),
            Err(MassPlanError::RequirementNotAllowed(kyrie.id))
        );
    }
    let untitled = PlanItemParts {
        title: " ".into(),
        ..kyrie.clone()
    };
    assert_eq!(
        PlanItem::restore(untitled),
        Err(MassPlanError::BlankField(PlanField::ItemTitle))
    );
}
