//! T3.6 acceptance tests for Duplicate for another Mass, Reuse for another
//! Celebration and review marks.

mod common;

use common::*;
use domain::mass_planning::{
    HeaderChoice, MassPlanError, MassPlans, NewPlan, NewValue, OnLocalContent, Outcome, Override,
    PlanDetails, ReadingContent, Season, TemplateItem, TemplateItemKind, TitleAppearance, TitleCue,
};
use domain::mass_sections::SectionError;

fn reading(reference: &str) -> ReadingContent {
    passage(Some(reference), Some(&format!("{reference} text")))
}

/// Plan 2 of a Sunday, with every kind of local choice made.
fn prepared() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    let plan = plan_id(2);
    let details = PlanDetails {
        choir: Some(choir(1)),
        presider: Some("Bishop Cruz".into()),
        notes: Some("Bring candles".into()),
        theme: Some(theme(2)),
        ..plans.plan(plan).expect("plan").details().clone()
    };
    plans
        .edit_details(plan, revision(11), details)
        .expect("details");
    let cue = TitleCue {
        title: Some("Own title".into()),
        ..plans.plan(plan).expect("plan").title_cue().clone()
    };
    plans.set_title_cue(plan, revision(12), cue).expect("cue");
    let song = Some(arrangement(1));
    plans
        .choose_arrangement(
            plan,
            revision(13),
            item[ENTRANCE],
            song,
            OnLocalContent::Refuse,
        )
        .expect("song");
    plans
        .set_reading(plan, revision(14), item[GOSPEL], reading("Lk 2"))
        .expect("reading");
    plans
        .set_item_theme(plan, revision(15), item[KYRIE], Some(theme(3)))
        .expect("theme");
    plans
        .set_header_choice(plan, revision(16), item[KYRIE], HeaderChoice::Hide)
        .expect("header");
    plans
        .set_override(plan, revision(17), item[GLORIA], Some(Override::Omit))
        .expect("override");
    plans
}

fn add_celebration(plans: &mut MassPlans, n: u16, day: &str, season: Option<Season>) {
    plans
        .create_celebration(
            celebration_id(n),
            revision(n),
            details(day, "Later", season),
        )
        .expect("celebration");
}

#[test]
fn a_same_language_duplicate_copies_everything_under_new_identities() {
    let mut plans = prepared();
    let mut new = new_plan(3, schedule(SATURDAY, "18:00", true));
    new.choir = NewValue::Set(Some(choir(2)));
    plans
        .duplicate(plan_id(2), new, source(3000))
        .expect("duplicate");
    let original = plans.plan(plan_id(2)).expect("source");
    let copy = plans.plan(plan_id(3)).expect("copy");

    assert_eq!(copy.celebration(), celebration_id(1));
    assert_eq!(copy.language(), "Cebuano");
    assert_eq!(copy.schedule(), schedule(SATURDAY, "18:00", true));
    assert_eq!(copy.template(), original.template());
    assert_eq!(copy.title_cue(), original.title_cue());
    let expected = PlanDetails {
        choir: Some(choir(2)),
        ..original.details().clone()
    };
    assert_eq!(copy.details(), &expected);
    for (copied, kept) in items(copy).iter().zip(items(original)) {
        assert_ne!(copied.id(), kept.id());
        assert_eq!(copied.title(), kept.title());
        assert_eq!(copied.requirement(), kept.requirement());
        assert_eq!(copied.inclusion(), kept.inclusion());
        assert_eq!(copied.content(), kept.content());
        assert_eq!(copied.theme(), kept.theme());
        assert_eq!(copied.header(), kept.header());
        assert_eq!(copied.needs_review(), kept.needs_review());
    }
    assert_eq!(items(copy).len(), 6);
    assert_ne!(
        copy.sections().sections()[0].id(),
        original.sections().sections()[0].id()
    );
}

#[test]
fn a_new_plan_keeps_the_sources_choir_unless_another_or_none_is_set() {
    let mut plans = prepared();
    add_celebration(&mut plans, 5, "2027-01-03", Some(Season::Christmas));
    let derivation = plans
        .derive(plan_id(2), &english(), |_, _| true, &latest(), source(9000))
        .expect("derive");
    let choices = [
        (NewValue::Keep, Some(choir(1))),
        (NewValue::Set(Some(choir(2))), Some(choir(2))),
        (NewValue::Set(None), None),
    ];
    for (n, (chosen, expected)) in (10..).step_by(3).zip(choices) {
        let new = |n, day| NewPlan {
            choir: chosen,
            ..new_plan(n, schedule(day, "09:00", false))
        };
        let mut other = plans.clone();
        plans
            .duplicate(plan_id(2), new(n, SUNDAY), source(n * 1000))
            .expect("duplicate");
        let target = celebration_id(5);
        plans
            .reuse(
                plan_id(2),
                target,
                new(n + 1, "2027-01-03"),
                source(n * 1000 + 100),
            )
            .expect("reuse");
        other
            .create_derived(&derivation, new(n + 2, SUNDAY))
            .expect("derived");
        for plan in [
            plans.plan(plan_id(n)),
            plans.plan(plan_id(n + 1)),
            other.plan(plan_id(n + 2)),
        ] {
            assert_eq!(plan.expect("made").details().choir, expected);
        }
    }

    // A template has no Choir to keep.
    let new = NewPlan {
        choir: NewValue::Keep,
        ..new_plan(40, sunday_morning())
    };
    let made = plans
        .create_from_template(
            celebration_id(1),
            new,
            &cebuano(),
            &parish(),
            &latest(),
            source(40_000),
        )
        .expect("plan");
    assert_eq!(made.details().choir, None);
}

#[test]
fn duplicating_a_reused_plan_keeps_its_review_marks() {
    let mut plans = prepared();
    add_celebration(&mut plans, 5, "2027-01-03", Some(Season::Christmas));
    let new = |n| new_plan(n, schedule("2027-01-03", "09:00", false));
    plans
        .reuse(plan_id(2), celebration_id(5), new(3), source(3000))
        .expect("reuse");
    plans
        .duplicate(plan_id(3), new(4), source(4000))
        .expect("duplicate");
    let marked: Vec<_> = items(plans.plan(plan_id(4)).expect("copy"))
        .iter()
        .map(|item| item.needs_review())
        .collect();
    assert_eq!(marked, [false, false, false, true, true, true]);
}

#[test]
fn reuse_keeps_the_title_cues_appearance_and_whether_it_is_on() {
    let mut plans = prepared();
    add_celebration(&mut plans, 5, "2027-01-03", Some(Season::Christmas));
    let cue = TitleCue {
        enabled: false,
        title: Some("Own title".into()),
        appearance: TitleAppearance::Theme(theme(8)),
    };
    plans
        .set_title_cue(plan_id(2), revision(30), cue.clone())
        .expect("cue");
    plans
        .reuse(
            plan_id(2),
            celebration_id(5),
            new_plan(3, schedule("2027-01-03", "09:00", false)),
            source(3000),
        )
        .expect("reuse");
    assert_eq!(
        plans.plan(plan_id(3)).expect("reused").title_cue(),
        &TitleCue { title: None, ..cue }
    );
}

#[test]
fn reuse_into_another_season_leaves_a_rule_that_names_only_days_unmarked() {
    let mut plans = plans_with_a_sunday();
    let creed = TemplateItem::new(
        item_id(712),
        "Creed",
        only_on_sundays(),
        TemplateItemKind::Hold,
    )
    .expect("creed");
    let gloria = song_slot(711, "Gloria", omit_in_lent());
    from_template(
        &mut plans,
        2,
        &template(700, "English", vec![gloria, creed]),
    );
    add_celebration(&mut plans, 5, "2027-02-14", Some(Season::Lent));
    plans
        .reuse(
            plan_id(2),
            celebration_id(5),
            new_plan(3, schedule("2027-02-14", "09:00", false)),
            source(3000),
        )
        .expect("reuse");
    let marked: Vec<_> = items(plans.plan(plan_id(3)).expect("reused"))
        .iter()
        .map(|item| item.needs_review())
        .collect();
    assert_eq!(marked, [true, false]);
}

#[test]
fn a_duplicate_and_its_source_stay_independent_in_both_directions() {
    let mut plans = prepared();
    plans
        .duplicate(plan_id(2), new_plan(3, sunday_morning()), source(3000))
        .expect("duplicate");
    let original = plans.plan(plan_id(2)).expect("source").clone();
    let copy_item = ids(plans.plan(plan_id(3)).expect("copy"));
    plans
        .choose_arrangement(
            plan_id(3),
            revision(30),
            copy_item[ENTRANCE],
            None,
            OnLocalContent::Refuse,
        )
        .expect("edit copy");
    assert_eq!(plans.plan(plan_id(2)), Ok(&original));

    let copy = plans.plan(plan_id(3)).expect("copy").clone();
    let item = ids(&original);
    plans
        .set_reading(
            plan_id(2),
            revision(31),
            item[GOSPEL],
            ReadingContent::default(),
        )
        .expect("edit source");
    assert_eq!(plans.plan(plan_id(3)), Ok(&copy));
}

#[test]
fn a_duplicate_takes_only_unused_identities() {
    let mut plans = prepared();
    let before = plans.clone();
    // The source holds the identities after 2000.
    assert!(matches!(
        plans.duplicate(plan_id(2), new_plan(3, sunday_morning()), source(2000)),
        Err(MassPlanError::DuplicateIdentity(_))
    ));
    from_template(&mut plans, 4, &cebuano());
    let with_two = plans.clone();
    assert!(matches!(
        plans.duplicate(plan_id(2), new_plan(3, sunday_morning()), source(4000)),
        Err(MassPlanError::Section(SectionError::DuplicateSection(_)))
    ));
    assert_eq!(plans, with_two);
    assert_ne!(before, with_two);
    assert_eq!(
        plans
            .duplicate(plan_id(9), new_plan(3, sunday_morning()), source(3000))
            .map(|_| ()),
        Err(MassPlanError::UnknownPlan(plan_id(9)))
    );
}

#[test]
fn reuse_needs_a_different_celebration() {
    let mut plans = prepared();
    let before = plans.clone();
    assert_eq!(
        plans
            .reuse(
                plan_id(2),
                celebration_id(1),
                new_plan(3, sunday_morning()),
                source(3000),
            )
            .map(|_| ()),
        Err(MassPlanError::SameCelebration)
    );
    assert_eq!(plans, before);
}

#[test]
fn reuse_copies_the_plan_marks_readings_and_drops_the_old_title() {
    let mut plans = prepared();
    // Another Sunday of the same season.
    add_celebration(&mut plans, 5, "2027-01-03", Some(Season::Christmas));
    plans
        .reuse(
            plan_id(2),
            celebration_id(5),
            new_plan(3, schedule("2027-01-03", "09:00", false)),
            source(3000),
        )
        .expect("reuse");
    let original = plans.plan(plan_id(2)).expect("source");
    let reused = plans.plan(plan_id(3)).expect("reused");

    assert_eq!(reused.celebration(), celebration_id(5));
    assert_eq!(reused.title_cue().title, None);
    assert_eq!(plans.title_of(plan_id(3)), Ok("Later"));
    assert_eq!(reused.details().presider.as_deref(), Some("Bishop Cruz"));
    assert_eq!(reused.details().location, original.details().location);
    assert_eq!(reused.details().notes, original.details().notes);
    assert_eq!(reused.details().theme, Some(theme(2)));
    assert_eq!(reused.details().choir, None);
    let marked: Vec<_> = items(reused)
        .iter()
        .map(|item| item.needs_review())
        .collect();
    assert_eq!(marked, [false, false, false, true, true, true]);
    for (copied, kept) in items(reused).iter().zip(items(original)) {
        assert_eq!(copied.content(), kept.content());
        assert_eq!(copied.theme(), kept.theme());
        assert_eq!(copied.header(), kept.header());
        assert_eq!(copied.inclusion(), kept.inclusion());
    }
    assert!(items(original).iter().all(|item| !item.needs_review()));
}

#[test]
fn a_reused_plan_and_its_source_stay_independent_in_both_directions() {
    let mut plans = prepared();
    add_celebration(&mut plans, 5, "2027-01-03", Some(Season::Christmas));
    plans
        .reuse(
            plan_id(2),
            celebration_id(5),
            new_plan(3, schedule("2027-01-03", "09:00", false)),
            source(3000),
        )
        .expect("reuse");
    let original = plans.plan(plan_id(2)).expect("source").clone();
    let reused_item = ids(plans.plan(plan_id(3)).expect("reused"));
    plans
        .set_reading(
            plan_id(3),
            revision(30),
            reused_item[GOSPEL],
            ReadingContent::default(),
        )
        .expect("edit reused");
    assert_eq!(plans.plan(plan_id(2)), Ok(&original));

    let reused = plans.plan(plan_id(3)).expect("reused").clone();
    let item = ids(&original);
    plans
        .choose_arrangement(
            plan_id(2),
            revision(31),
            item[ENTRANCE],
            None,
            OnLocalContent::Refuse,
        )
        .expect("edit source");
    assert_eq!(plans.plan(plan_id(3)), Ok(&reused));
}

#[test]
fn reuse_into_another_season_marks_seasonal_items_and_works_out_results_again() {
    let mut plans = prepared();
    add_celebration(&mut plans, 5, "2027-02-14", Some(Season::Lent));
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    plans
        .set_override(plan_id(2), revision(40), item[GLORIA], None)
        .expect("no override");
    let reuse = |plans: &mut MassPlans, n: u16| {
        plans
            .reuse(
                plan_id(2),
                celebration_id(5),
                new_plan(n, schedule("2027-02-14", "09:00", false)),
                source(n * 1000),
            )
            .expect("reuse");
    };
    reuse(&mut plans, 3);
    let gloria = items(plans.plan(plan_id(3)).expect("reused"))[GLORIA];
    assert!(gloria.needs_review());
    assert_eq!(gloria.inclusion().effective(), Outcome::Omitted);

    // The operator's own choice stays beside the new result.
    plans
        .set_override(
            plan_id(2),
            revision(41),
            item[GLORIA],
            Some(Override::Include),
        )
        .expect("override");
    reuse(&mut plans, 4);
    let gloria = items(plans.plan(plan_id(4)).expect("reused"))[GLORIA];
    assert_eq!(gloria.inclusion().operator(), Some(Override::Include));
    assert_eq!(gloria.inclusion().automatic().outcome, Outcome::Omitted);
}

#[test]
fn review_marks_are_cleared_one_at_a_time_or_all_readings_as_shown() {
    let mut plans = prepared();
    add_celebration(&mut plans, 5, "2027-02-14", Some(Season::Lent));
    plans
        .reuse(
            plan_id(2),
            celebration_id(5),
            new_plan(3, schedule("2027-02-14", "09:00", false)),
            source(3000),
        )
        .expect("reuse");
    let item = ids(plans.plan(plan_id(3)).expect("plan"));
    let shown = plans
        .plan(plan_id(3))
        .expect("plan")
        .readings_needing_review();
    assert_eq!(shown, [item[FIRST_READING], item[PSALM], item[GOSPEL]]);

    let before = plans.clone();
    assert_eq!(
        plans.clear_review(plan_id(3), revision(50), item[ENTRANCE]),
        Err(MassPlanError::NotMarked(item[ENTRANCE]))
    );
    assert_eq!(plans, before);
    plans
        .clear_review(plan_id(3), revision(50), item[PSALM])
        .expect("one");

    // The list shown before that change is stale now.
    let before = plans.clone();
    assert_eq!(
        plans.clear_reading_reviews(plan_id(3), revision(51), &shown),
        Err(MassPlanError::StaleReviewList)
    );
    assert_eq!(
        plans.clear_reading_reviews(plan_id(3), revision(51), &[item[GOSPEL]]),
        Err(MassPlanError::StaleReviewList)
    );
    assert_eq!(plans, before);

    plans
        .clear_reading_reviews(
            plan_id(3),
            revision(51),
            &[item[GOSPEL], item[FIRST_READING]],
        )
        .expect("all");
    let plan = plans.plan(plan_id(3)).expect("plan");
    assert!(plan.readings_needing_review().is_empty());
    // Clearing all readings leaves the seasonal mark.
    assert!(items(plan)[GLORIA].needs_review());
}
