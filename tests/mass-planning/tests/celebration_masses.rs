//! The T3.6 E2E: one Sunday Celebration and every way of planning its Masses.

mod common;

use common::*;
use domain::mass_planning::{
    Finding, HydrateCelebration, HydratePlan, HydrateTemplate, ItemContent, MassPlan, MassPlans,
    MassTemplates, OnLocalContent, ReadingContent, Season, TitleAppearance, TitleCue,
};

#[test]
fn one_sunday_holds_independent_masses_that_change_only_by_their_own_edits() {
    let mut plans = plans_with_a_sunday();
    let cebuano = cebuano();
    let mut templates = MassTemplates::new();
    templates
        .create(
            cebuano.id(),
            cebuano.revision(),
            HydrateTemplate::from(&cebuano).draft,
        )
        .expect("template");
    let english = english();
    let mut defaults = parish();

    // Saturday's anticipated Mass, then Sunday's Cebuano and English ones.
    plans
        .create_from_template(
            celebration_id(1),
            new_plan(2, schedule(SATURDAY, "18:00", true)),
            &cebuano,
            &defaults,
            &latest(),
            source(2000),
        )
        .expect("anticipated");
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    let song = Some(arrangement(1));
    let gospel = passage(Some("Lk 2:22-40"), Some("Sa pag-abot sa panahon"));
    plans
        .choose_arrangement(
            plan_id(2),
            revision(20),
            item[ENTRANCE],
            song,
            OnLocalContent::Refuse,
        )
        .expect("song");
    plans
        .set_reading(plan_id(2), revision(21), item[GOSPEL], gospel.clone())
        .expect("gospel");
    plans
        .duplicate(plan_id(2), new_plan(3, sunday_morning()), source(3000))
        .expect("same language");
    let derivation = plans
        .derive(
            plan_id(2),
            &english,
            |_, language| language == "English",
            &latest(),
            source(4000),
        )
        .expect("derivation");
    plans
        .create_derived(&derivation, new_plan(4, schedule(SUNDAY, "17:00", false)))
        .expect("English");

    let cebuano_sunday = plans.plan(plan_id(3)).expect("plan");
    assert_eq!(reading_of(items(cebuano_sunday)[GOSPEL]), &gospel);
    let english_sunday = plans.plan(plan_id(4)).expect("plan");
    assert_eq!(items(english_sunday)[ENTRANCE].arrangement(), song);
    assert_eq!(
        reading_of(items(english_sunday)[GOSPEL]),
        &ReadingContent::default()
    );
    assert_eq!(
        english_sunday.header_for(ids(english_sunday)[PSALM], None),
        Ok(Some("English psalm"))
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

    // The copy keeps the template's content, Library links included. A fresh
    // plan shows it before anything was filled in.
    let linked = |plan: &MassPlan| {
        items(plan)
            .iter()
            .map(|item| (item.title().clone(), item.content().clone()))
            .collect::<Vec<_>>()
    };
    let mut fresh = plans_with_a_sunday();
    from_template(&mut fresh, 9, &cebuano);
    let from_template: Vec<_> = cebuano.sections().sections()[0]
        .items()
        .iter()
        .map(|item| (item.title().into(), ItemContent::from(item.kind())))
        .collect();
    assert_eq!(linked(fresh.plan(plan_id(9)).expect("plan")), from_template);
    let kept = linked(plans.plan(plan_id(2)).expect("plan"));
    for position in [GLORIA, KYRIE, FIRST_READING, PSALM] {
        assert_eq!(kept[position], from_template[position]);
    }
    // Editing a plan never changes its template.
    assert_eq!(templates.template(cebuano.id()), Ok(&cebuano));

    // Editing the template changes no existing plan.
    let existing: Vec<_> = plans.plans().cloned().collect();
    let kyrie = cebuano.sections().sections()[0].items()[KYRIE].id();
    let section = cebuano.sections().sections()[0].id();
    templates
        .edit_sections(cebuano.id(), revision(19), |sections| {
            sections.rename_section(section, "Renamed")?;
            sections.remove_item(kyrie).map(|_| ())
        })
        .expect("edit template");
    assert_eq!(plans.plans().cloned().collect::<Vec<_>>(), existing);
    let edited = templates.template(cebuano.id()).expect("template").clone();

    // Later changes to a source plan and the Parish defaults.
    let others =
        |plans: &MassPlans| [3, 4, 6].map(|n| plans.plan(plan_id(n)).expect("plan").clone());
    let kept = others(&plans);
    plans
        .set_reading(
            plan_id(2),
            revision(22),
            item[GOSPEL],
            ReadingContent::default(),
        )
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
            &edited,
            &defaults,
            &latest(),
            source(7000),
        )
        .expect("after the change");
    let latest = plans.plan(plan_id(7)).expect("plan");
    assert_eq!(latest.details().presider.as_deref(), Some("Fr. Santos"));
    assert_eq!(items(latest).len(), from_template.len() - 1);
    assert_eq!(
        items(plans.plan(plan_id(2)).expect("plan")).len(),
        from_template.len()
    );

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
