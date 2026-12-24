//! The T3.6 E2E: one Sunday Celebration and every way of planning its Masses.

mod common;

use common::*;
use domain::mass_planning::{
    Filling, Finding, HydrateCelebration, HydratePlan, MassPlans, Season, TitleAppearance, TitleCue,
};

#[test]
fn one_sunday_holds_independent_masses_that_change_only_by_their_own_edits() {
    let mut plans = plans_with_a_sunday();
    let cebuano = cebuano();
    let english = english();
    let mut defaults = parish();

    // Saturday's anticipated Mass, then Sunday's Cebuano and English ones.
    plans
        .create_from_template(
            celebration_id(1),
            new_plan(2, schedule(SATURDAY, "18:00", true)),
            &cebuano,
            &defaults,
            source(2000),
        )
        .expect("anticipated");
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    let song = Filling::Arrangement(arrangement(1));
    let gospel = Filling::Reading {
        reference: "Lk 2:22-40".into(),
        text: "Sa pag-abot sa panahon".into(),
    };
    plans
        .set_filling(plan_id(2), revision(20), item[ENTRANCE], Some(song.clone()))
        .expect("song");
    plans
        .set_filling(plan_id(2), revision(21), item[GOSPEL], Some(gospel.clone()))
        .expect("gospel");
    plans
        .duplicate(plan_id(2), new_plan(3, sunday_morning()), source(3000))
        .expect("same language");
    let derivation = plans
        .derive(
            plan_id(2),
            &english,
            |_, language| language == "English",
            source(4000),
        )
        .expect("derivation");
    plans
        .create_derived(&derivation, new_plan(4, schedule(SUNDAY, "17:00", false)))
        .expect("English");

    let cebuano_sunday = plans.plan(plan_id(3)).expect("plan");
    assert_eq!(items(cebuano_sunday)[GOSPEL].filling(), Some(&gospel));
    let english_sunday = plans.plan(plan_id(4)).expect("plan");
    assert_eq!(items(english_sunday)[ENTRANCE].filling(), Some(&song));
    assert_eq!(items(english_sunday)[GOSPEL].filling(), None);
    assert_eq!(
        english_sunday.header_for(ids(english_sunday)[PSALM]),
        Some("English psalm")
    );

    // Reuse the Cebuano Sunday for a later date in Lent.
    plans
        .create_celebration(
            celebration_id(5),
            revision(5),
            details("2027-02-14", "First Sunday of Lent", Some(Season::Lent)),
        )
        .expect("Lent");
    plans
        .reuse(
            plan_id(3),
            celebration_id(5),
            new_plan(6, schedule("2027-02-14", "09:00", false)),
            source(6000),
        )
        .expect("reuse");
    let reused = ids(plans.plan(plan_id(6)).expect("plan"));
    assert_eq!(
        plans
            .plan(plan_id(6))
            .expect("plan")
            .readings_needing_review(),
        [reused[FIRST_READING], reused[PSALM], reused[GOSPEL]]
    );

    // Later changes to a source plan, the template and the Parish defaults.
    let others =
        |plans: &MassPlans| [3, 4, 6].map(|n| plans.plan(plan_id(n)).expect("plan").clone());
    let kept = others(&plans);
    plans
        .set_filling(plan_id(2), revision(22), item[GOSPEL], None)
        .expect("edit source");
    let cue = TitleCue {
        enabled: true,
        title: None,
        appearance: TitleAppearance::Theme(theme(77)),
    };
    plans
        .set_title_cue(plan_id(2), revision(23), cue)
        .expect("cue");
    defaults.presider = Some("Fr. Santos".into());
    assert_eq!(others(&plans), kept);
    for n in [2, 3, 4, 6] {
        let plan = plans.plan(plan_id(n)).expect("plan");
        assert_eq!(plan.details().presider.as_deref(), Some("Fr. Ramon"), "{n}");
    }
    plans
        .create_from_template(
            celebration_id(1),
            new_plan(7, sunday_morning()),
            &cebuano,
            &defaults,
            source(7000),
        )
        .expect("after the change");
    let latest = plans.plan(plan_id(7)).expect("plan");
    assert_eq!(latest.details().presider.as_deref(), Some("Fr. Santos"));

    // Editing the shared Celebration rewrites no plan.
    let before: Vec<_> = plans.plans().cloned().collect();
    let touched = plans
        .edit_celebration(
            celebration_id(1),
            revision(30),
            details(SUNDAY, "Feast of the Holy Family", Some(Season::Lent)),
        )
        .expect("edit");
    assert_eq!(touched, [plan_id(2), plan_id(3), plan_id(4), plan_id(7)]);
    assert_eq!(plans.plans().cloned().collect::<Vec<_>>(), before);
    assert_eq!(plans.title_of(plan_id(4)), Ok("Feast of the Holy Family"));
    assert!(
        plans
            .findings(plan_id(4))
            .expect("findings")
            .iter()
            .any(|finding| matches!(finding, Finding::RuleChanged { .. }))
    );

    // Everything can be stored and rebuilt.
    let rebuilt = MassPlans::hydrate(
        plans.celebrations().map(HydrateCelebration::from).collect(),
        plans.plans().map(HydratePlan::from).collect(),
        vec![],
    );
    assert_eq!(rebuilt, Ok(plans));
}
