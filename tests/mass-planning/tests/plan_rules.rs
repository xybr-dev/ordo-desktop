//! T3.6 acceptance tests for what a Mass plan may hold and how each way of
//! making one treats the schedule, Presider and location.

mod common;

use common::*;
use domain::mass_planning::{
    CopiedItem, Evaluation, Filling, Inclusion, MassPlanError, MassPlans, NewPlan, NewText,
    Outcome, PlanField, PlanItem, PlanItemState, Reason, Requirement, ScheduleError, Season,
    TemplateItem, TemplateItemKind,
};

fn reading(reference: Option<&str>, text: Option<&str>) -> Filling {
    Filling::Reading {
        reference: reference.map(str::to_owned),
        text: text.map(str::to_owned),
    }
}

/// Plan 2 and a Lent Celebration, number 5, that it was reused into as plan 3.
fn reused_into_lent() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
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
    plans
}

fn marks(plans: &MassPlans, n: u16) -> Vec<bool> {
    items(plans.plan(plan_id(n)).expect("plan"))
        .iter()
        .map(|item| item.needs_review())
        .collect()
}

#[test]
fn changing_a_marked_reading_clears_its_mark() {
    let mut plans = reused_into_lent();
    let item = ids(plans.plan(plan_id(3)).expect("plan"));
    let filled = reading(Some("Lk 2"), None);
    plans
        .set_filling(plan_id(3), revision(30), item[GOSPEL], Some(filled))
        .expect("fill");
    assert_eq!(marks(&plans, 3), [false, true, false, true, true, false]);
}

#[test]
fn an_unchanged_filling_or_another_edit_keeps_the_mark() {
    let mut plans = reused_into_lent();
    let item = ids(plans.plan(plan_id(3)).expect("plan"));
    let marked = marks(&plans, 3);
    plans
        .set_filling(plan_id(3), revision(30), item[GOSPEL], None)
        .expect("still empty");
    plans
        .set_item_theme(plan_id(3), revision(31), item[GOSPEL], Some(theme(1)))
        .expect("theme");
    // A seasonal mark on a slot that is no Reading is not an edit of a Reading.
    let song = Filling::Arrangement(arrangement(1));
    plans
        .set_filling(plan_id(3), revision(32), item[GLORIA], Some(song))
        .expect("song");
    assert_eq!(marks(&plans, 3), marked);
}

#[test]
fn a_section_edit_cannot_change_a_review_mark() {
    let mut plans = reused_into_lent();
    let plan = plans.plan(plan_id(3)).expect("plan");
    let section = plan.sections().sections()[0].id();
    let gospel = items(plan)[GOSPEL].clone();
    let entrance = items(plan)[ENTRANCE].clone();
    let before = plans.clone();
    for (old, needs_review) in [(&gospel, false), (&entrance, true)] {
        let state = PlanItemState {
            needs_review,
            ..PlanItemState::default()
        };
        let changed = PlanItem::restore(old.copied().clone(), state).expect("item");
        assert_eq!(
            plans.edit_sections(plan_id(3), revision(30), &latest(), |sections| {
                sections.replace_item(changed)
            }),
            Err(MassPlanError::ReviewMarkChanged(old.id()))
        );
    }
    // Taking it out and putting it back unmarked is the same change.
    let unmarked = PlanItem::new(gospel.copied().clone()).expect("item");
    assert_eq!(
        plans.edit_sections(plan_id(3), revision(30), &latest(), |sections| {
            sections.remove_item(unmarked.id())?;
            sections.add_item(section, 0, unmarked.clone())
        }),
        Err(MassPlanError::ReviewMarkChanged(gospel.id()))
    );
    assert_eq!(plans, before);
}

#[test]
fn a_reading_needs_a_reference_or_a_text_and_neither_is_blank() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    let before = plans.clone();
    for (error, filling) in [
        (MassPlanError::EmptyReading, reading(None, None)),
        (
            MassPlanError::BlankField(PlanField::ReadingReference),
            reading(Some(" "), Some("text")),
        ),
        (
            MassPlanError::BlankField(PlanField::ReadingText),
            reading(None, Some("\n")),
        ),
    ] {
        assert_eq!(
            plans.set_filling(plan_id(2), revision(3), item[GOSPEL], Some(filling)),
            Err(error)
        );
    }
    assert_eq!(plans, before);
    for (n, position, filling) in [
        (3, GOSPEL, reading(Some("Lk 2"), None)),
        (4, PSALM, reading(None, Some("Antiphon"))),
    ] {
        plans
            .set_filling(plan_id(2), revision(n), item[position], Some(filling))
            .expect("partial reading");
    }
    let findings = plans.findings(plan_id(2)).expect("findings");
    for position in [GOSPEL, PSALM] {
        assert!(!findings.contains(&domain::mass_planning::Finding::EmptySlot(item[position])));
    }
}

#[test]
fn an_item_holds_only_a_result_its_requirement_can_give() {
    let copied = |requirement, outcome, reason| {
        let kind = TemplateItemKind::SongSlot {
            moment: "Entrance".into(),
        };
        let item = TemplateItem::new(item_id(1), "Entrance", requirement, kind).expect("item");
        CopiedItem::new(item, Inclusion::new(Evaluation { outcome, reason }))
    };
    let refused = Err(MassPlanError::ImpossibleResult(item_id(1)));
    for (requirement, outcome, reason) in [
        (
            Requirement::Required,
            Outcome::Omitted,
            Reason::Unconditional,
        ),
        (Requirement::Optional, Outcome::Included, Reason::NotMatched),
        // Omitted in Lent: a match cannot include it.
        (
            omit_in_lent(),
            Outcome::Included,
            Reason::Matched {
                day: None,
                season: Some(Season::Lent),
            },
        ),
        (omit_in_lent(), Outcome::Included, Reason::Unconditional),
    ] {
        let item = copied(requirement, outcome, reason);
        assert_eq!(PlanItem::new(item.clone()).map(|_| ()), refused);
        let restored = PlanItem::restore(item, PlanItemState::default());
        assert_eq!(restored.map(|_| ()), refused);
    }
    for (requirement, outcome, reason) in [
        (
            Requirement::Required,
            Outcome::Included,
            Reason::Unconditional,
        ),
        (omit_in_lent(), Outcome::Included, Reason::NotMatched),
        (
            only_on_sundays(),
            Outcome::Unresolved,
            Reason::Missing {
                day: true,
                season: false,
            },
        ),
    ] {
        assert!(PlanItem::new(copied(requirement, outcome, reason)).is_ok());
    }
}

#[test]
fn clearing_all_readings_is_refused_when_none_is_marked() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let before = plans.clone();
    assert_eq!(
        plans.clear_reading_reviews(plan_id(2), revision(3), &[]),
        Err(MassPlanError::NoMarkedReading)
    );
    assert_eq!(plans, before);
}

/// Makes plan n of a Celebration by each of the five ways, from plan 2.
fn every_way(
    plans: &MassPlans,
    new: &NewPlan,
) -> Vec<(&'static str, MassPlans, Result<(), MassPlanError>)> {
    let target = |new: &NewPlan| {
        // Reuse goes to the Sunday one week later.
        let mut moved = new.clone();
        if moved.schedule == sunday_morning() {
            moved.schedule = schedule("2027-01-03", "09:00", false);
        }
        moved
    };
    let template = cebuano();
    let english = english();
    let mut ways = Vec::new();
    let mut run = |name, make: &dyn Fn(&mut MassPlans) -> Result<(), MassPlanError>| {
        let mut library = plans.clone();
        let result = make(&mut library);
        ways.push((name, library, result));
    };
    run("template", &|library| {
        library
            .create_from_template(
                celebration_id(1),
                new.clone(),
                &template,
                &parish(),
                &latest(),
                source(3000),
            )
            .map(|_| ())
    });
    run("empty", &|library| {
        library
            .create_empty(
                celebration_id(1),
                new.clone(),
                "Latin",
                &parish(),
                source(3000),
            )
            .map(|_| ())
    });
    run("duplicate", &|library| {
        library
            .duplicate(plan_id(2), new.clone(), source(3000))
            .map(|_| ())
    });
    run("derived", &|library| {
        let derivation =
            library.derive(plan_id(2), &english, |_, _| false, &latest(), source(3000))?;
        library.create_derived(&derivation, new.clone()).map(|_| ())
    });
    run("reuse", &|library| {
        library
            .reuse(plan_id(2), celebration_id(5), target(new), source(3000))
            .map(|_| ())
    });
    ways
}

/// Plan 2 with its own Presider and location, and a second Sunday, number 5.
fn two_sundays() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let mut kept = plans.plan(plan_id(2)).expect("plan").details().clone();
    kept.presider = Some("Bishop Cruz".into());
    kept.location = Some("Chapel".into());
    plans
        .edit_details(plan_id(2), revision(20), kept)
        .expect("details");
    plans
        .create_celebration(
            celebration_id(5),
            revision(5),
            details("2027-01-03", "Epiphany", Some(Season::Christmas)),
        )
        .expect("celebration");
    plans
}

#[test]
fn every_way_of_making_a_plan_refuses_a_bad_schedule_and_changes_nothing() {
    let plans = two_sundays();
    let new = new_plan(3, schedule("2026-12-20", "09:00", false));
    for (way, library, result) in every_way(&plans, &new) {
        assert_eq!(
            result,
            Err(MassPlanError::Schedule(ScheduleError::OtherDay)),
            "{way}"
        );
        assert_eq!(library, plans, "{way}");
    }
}

#[test]
fn every_way_of_making_a_plan_keeps_or_sets_the_presider_and_location() {
    let plans = two_sundays();
    let new = new_plan(3, sunday_morning());
    for (way, library, result) in every_way(&plans, &new) {
        assert_eq!(result, Ok(()), "{way}");
        let details = library.plan(plan_id(3)).expect("plan").details().clone();
        let (presider, location) = match way {
            "template" | "empty" => ("Fr. Ramon", "Main church"),
            _ => ("Bishop Cruz", "Chapel"),
        };
        assert_eq!(details.presider.as_deref(), Some(presider), "{way}");
        assert_eq!(details.location.as_deref(), Some(location), "{way}");
    }
    let set = NewPlan {
        presider: NewText::Set(Some("Fr. Santos".into())),
        location: NewText::Set(None),
        ..new
    };
    for (way, library, result) in every_way(&plans, &set) {
        assert_eq!(result, Ok(()), "{way}");
        let details = library.plan(plan_id(3)).expect("plan").details().clone();
        assert_eq!(details.presider.as_deref(), Some("Fr. Santos"), "{way}");
        assert_eq!(details.location, None, "{way}");
    }
}

#[test]
fn every_way_of_making_a_plan_refuses_a_blank_presider_or_location() {
    let plans = two_sundays();
    let blank = |field| {
        let mut new = new_plan(3, sunday_morning());
        let text = NewText::Set(Some(" ".into()));
        match field {
            PlanField::Presider => new.presider = text,
            _ => new.location = text,
        }
        new
    };
    for field in [PlanField::Presider, PlanField::Location] {
        for (way, library, result) in every_way(&plans, &blank(field)) {
            assert_eq!(result, Err(MassPlanError::BlankField(field)), "{way}");
            assert_eq!(library, plans, "{way}");
        }
    }
}
