//! T3.6 acceptance tests for Duplicate for another Mass in another language.

mod common;

use common::*;
use domain::identity::ArrangementId;
use domain::mass_planning::{
    Derivation, HeaderChoice, HydrateTemplate, LiturgicalColor, MassPlanError, MassPlans,
    MassTemplate, MassTemplates, NewValue, NotCopied, OnLocalContent, Outcome, Override,
    PlanDetails, Requirement, Season, TitleAppearance, TitleCue,
};

/// Arrangement 1 is sung in English and arrangement 2 only in Cebuano; no
/// other arrangement is known.
fn languages(id: ArrangementId, language: &str) -> bool {
    (id == arrangement(1) && language == "English")
        || (id == arrangement(2) && language == "Cebuano")
}

/// A Cebuano plan 2 with two Gloria slots, one entrance slot and a reading.
fn source_plan(arrangements: [u16; 3]) -> MassPlans {
    let mut plans = plans_with_a_sunday();
    let template = template(
        500,
        "Cebuano",
        vec![
            song_slot(510, "Entrance", Requirement::Required),
            song_slot(511, "Gloria", Requirement::Optional),
            song_slot(512, " gloria ", Requirement::Optional),
            reading_slot(513, "Gospel", domain::mass_planning::ReadingRole::Gospel),
            response(514, "Kyrie", 900),
        ],
    );
    from_template(&mut plans, 2, &template);
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    for (position, n) in arrangements.into_iter().enumerate() {
        plans
            .choose_arrangement(
                plan_id(2),
                revision(20 + position as u16),
                item[position],
                Some(arrangement(n)),
                OnLocalContent::Refuse,
            )
            .expect("song");
    }
    plans
        .set_reading(
            plan_id(2),
            revision(23),
            item[3],
            passage(Some("Lk 2"), Some("Ug")),
        )
        .expect("reading");
    plans
}

fn target(glorias: usize) -> MassTemplate {
    let mut items = vec![song_slot(610, "ENTRANCE", Requirement::Required)];
    items.extend((0..glorias).map(|n| song_slot(611 + n as u16, "Gloria", Requirement::Optional)));
    items.push(reading_slot(
        620,
        "Gospel",
        domain::mass_planning::ReadingRole::Gospel,
    ));
    items.push(response(621, "Lord, have mercy", 901));
    template(600, "English", items)
}

fn derive(plans: &MassPlans, template: &MassTemplate) -> Derivation {
    plans
        .derive(plan_id(2), template, languages, &latest(), source(3000))
        .expect("derivation")
}

#[test]
fn a_derivation_takes_the_target_structure_and_pairs_songs_first_with_first() {
    let mut plans = source_plan([1, 1, 2]);
    let source_ids = ids(plans.plan(plan_id(2)).expect("plan"));
    let template = target(2);
    let derivation = derive(&plans, &template);
    let summary = derivation.summary().clone();
    let mut new = new_plan(3, schedule(SATURDAY, "18:00", true));
    new.choir = NewValue::Set(Some(choir(2)));
    let before = plans.clone();
    plans.create_derived(&derivation, new).expect("plan");
    assert_eq!(plans.plan(plan_id(2)), before.plan(plan_id(2)));

    let plan = plans.plan(plan_id(3)).expect("plan");
    assert_eq!(plan.language(), "English");
    assert_eq!(plan.celebration(), celebration_id(1));
    assert_eq!(plan.template().expect("provenance").template, template.id());
    assert_eq!(plan.details().choir, Some(choir(2)));
    assert_eq!(
        plan.details().response_header.as_deref(),
        Some("English response")
    );
    let item = ids(plan);
    let songs: Vec<_> = items(plan).iter().map(|item| item.arrangement()).collect();
    let song = Some(arrangement(1));
    assert_eq!(songs, [song, song, None, None, None]);
    assert!(items(plan)[3].content().is_empty());
    assert_eq!(items(plan)[4].title().for_operator(), "Lord, have mercy");

    assert_eq!(
        summary.kept_arrangements,
        [(item[0], arrangement(1)), (item[1], arrangement(1))]
    );
    assert_eq!(summary.unfinished, [item[2], item[3]]);
    assert_eq!(
        summary.not_copied,
        [
            NotCopied::Arrangement {
                item: source_ids[2],
                arrangement: arrangement(2)
            },
            // The source's response is not listed: the target has its own.
            NotCopied::Reading(source_ids[3]),
        ]
    );
}

#[test]
fn fewer_target_slots_leave_the_later_songs_behind() {
    let plans = source_plan([1, 1, 1]);
    let source_ids = ids(plans.plan(plan_id(2)).expect("plan"));
    let derivation = derive(&plans, &target(1));
    let not_copied = &derivation.summary().not_copied;
    assert!(not_copied.contains(&NotCopied::Item(source_ids[2])));
    assert_eq!(derivation.summary().kept_arrangements.len(), 2);
}

#[test]
fn an_arrangement_of_another_or_unknown_language_is_not_kept() {
    let plans = source_plan([2, 7, 1]);
    let source_ids = ids(plans.plan(plan_id(2)).expect("plan"));
    let derivation = derive(&plans, &target(2));
    let summary = derivation.summary();
    let lost = |position: usize, n| NotCopied::Arrangement {
        item: source_ids[position],
        arrangement: arrangement(n),
    };
    assert!(summary.not_copied.contains(&lost(0, 2)));
    assert!(summary.not_copied.contains(&lost(1, 7)));
    assert_eq!(summary.kept_arrangements.len(), 1);
}

#[test]
fn the_mass_theme_is_kept_and_notes_title_text_and_overrides_are_not() {
    let mut plans = source_plan([1, 1, 1]);
    let source_ids = ids(plans.plan(plan_id(2)).expect("plan"));
    let details = PlanDetails {
        theme: Some(theme(2)),
        notes: Some("Private".into()),
        presider: Some("Bishop Cruz".into()),
        ..plans.plan(plan_id(2)).expect("plan").details().clone()
    };
    plans
        .edit_details(plan_id(2), revision(30), details)
        .expect("details");
    let cue = TitleCue {
        title: Some("Pista".into()),
        ..plans.plan(plan_id(2)).expect("plan").title_cue().clone()
    };
    plans
        .set_title_cue(plan_id(2), revision(31), cue)
        .expect("cue");
    plans
        .set_item_theme(plan_id(2), revision(32), source_ids[0], Some(theme(3)))
        .expect("theme");
    plans
        .set_override(
            plan_id(2),
            revision(33),
            source_ids[1],
            Some(Override::Omit),
        )
        .expect("override");

    let derivation = derive(&plans, &target(2));
    let summary = derivation.summary();
    assert_eq!(summary.kept_theme, Some(theme(2)));
    assert_eq!(
        summary.not_copied[..4],
        [
            NotCopied::Notes,
            NotCopied::TitleText,
            NotCopied::Overrides(source_ids[0]),
            NotCopied::Overrides(source_ids[1]),
        ]
    );
    plans
        .create_derived(&derivation, new_plan(3, sunday_morning()))
        .expect("plan");
    let plan = plans.plan(plan_id(3)).expect("plan");
    assert_eq!(plan.details().theme, Some(theme(2)));
    assert_eq!(plan.details().notes, None);
    assert_eq!(plan.details().presider.as_deref(), Some("Bishop Cruz"));
    assert_eq!(plan.title_cue().title, None);
    assert!(items(plan).iter().all(|item| {
        item.theme().is_none()
            && item
                .header()
                .is_none_or(|header| *header == HeaderChoice::Inherit)
            && item.inclusion().operator().is_none()
    }));
}

#[test]
fn a_derivation_works_out_rules_under_the_celebration_and_omits_what_they_omit() {
    let mut plans = source_plan([1, 1, 1]);
    plans
        .edit_celebration(
            celebration_id(1),
            revision(40),
            details(SUNDAY, "Holy Family", Some(Season::Lent)),
        )
        .expect("Lent");
    let target = template(
        600,
        "English",
        vec![
            song_slot(610, "Gloria", omit_in_lent()),
            song_slot(611, "Recessional", only_on_sundays()),
        ],
    );
    let derivation = derive(&plans, &target);
    let item: Vec<_> = derivation
        .sections()
        .sections()
        .iter()
        .flat_map(|section| section.items())
        .collect();
    assert_eq!(item[0].inclusion().effective(), Outcome::Omitted);
    assert_eq!(item[1].inclusion().effective(), Outcome::Included);
    assert_eq!(derivation.summary().unfinished, [item[1].id()]);
}

#[test]
fn a_header_choice_is_reported_and_location_and_title_appearance_are_kept() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let source_ids = ids(plans.plan(plan_id(2)).expect("plan"));
    plans
        .set_header_choice(
            plan_id(2),
            revision(30),
            source_ids[PSALM],
            HeaderChoice::Hide,
        )
        .expect("header");
    let cue = TitleCue {
        appearance: TitleAppearance::Theme(theme(8)),
        ..TitleCue::default()
    };
    plans
        .set_title_cue(plan_id(2), revision(31), cue.clone())
        .expect("cue");
    let derivation = derive(&plans, &english());
    assert_eq!(
        derivation.summary().not_copied,
        [NotCopied::Overrides(source_ids[PSALM])]
    );
    plans
        .create_derived(&derivation, new_plan(3, sunday_morning()))
        .expect("plan");
    let plan = plans.plan(plan_id(3)).expect("plan");
    assert_eq!(plan.details().location.as_deref(), Some("Main church"));
    assert_eq!(plan.title_cue(), &cue);
}

#[test]
fn a_title_cue_that_was_turned_off_comes_back_on_and_the_summary_says_so() {
    let mut plans = source_plan([1, 1, 1]);
    let cue = TitleCue {
        enabled: false,
        ..TitleCue::default()
    };
    plans
        .set_title_cue(plan_id(2), revision(30), cue)
        .expect("cue");
    let derivation = derive(&plans, &target(2));
    assert!(
        derivation
            .summary()
            .not_copied
            .contains(&NotCopied::TitleTurnedOff)
    );
    plans
        .create_derived(&derivation, new_plan(3, sunday_morning()))
        .expect("plan");
    assert!(plans.plan(plan_id(3)).expect("plan").title_cue().enabled);
}

#[test]
fn a_derivation_is_stale_when_what_rules_know_of_the_celebration_changed() {
    let mut plans = source_plan([1, 1, 1]);
    let derivation = derive(&plans, &target(2));
    let mut renamed = details(SUNDAY, "Renamed", Some(Season::Christmas));
    renamed.color = Some(LiturgicalColor::White);
    plans
        .edit_celebration(celebration_id(1), revision(40), renamed)
        .expect("rename");
    plans
        .clone()
        .create_derived(&derivation, new_plan(3, sunday_morning()))
        .expect("a new title and color change no rule");
    plans
        .edit_celebration(
            celebration_id(1),
            revision(41),
            details(SUNDAY, "Renamed", Some(Season::Lent)),
        )
        .expect("Lent");
    let before = plans.clone();
    assert_eq!(
        plans
            .create_derived(&derivation, new_plan(3, sunday_morning()))
            .map(|_| ()),
        Err(MassPlanError::StaleDerivation)
    );
    assert_eq!(plans, before);
}

#[test]
fn a_template_in_the_source_language_or_archived_is_refused() {
    let plans = source_plan([1, 1, 1]);
    let refused = |template: &MassTemplate| {
        plans
            .derive(plan_id(2), template, languages, &latest(), source(3000))
            .map(|_| ())
    };
    assert_eq!(
        refused(&cebuano()),
        Err(MassPlanError::SameLanguageTemplate)
    );
    let mut stored = HydrateTemplate::from(&target(2));
    stored.fallback = false;
    stored.archived = true;
    let id = stored.id;
    let library = MassTemplates::hydrate(vec![stored], vec![]).expect("library");
    assert_eq!(
        refused(library.template(id).expect("template")),
        Err(MassPlanError::ArchivedTemplate(id))
    );
}

#[test]
fn creating_a_derivation_needs_an_unchanged_source_and_unused_identities() {
    let mut plans = source_plan([1, 1, 1]);
    let derivation = derive(&plans, &target(2));
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    let mut changed = plans.clone();
    changed
        .choose_arrangement(
            plan_id(2),
            revision(30),
            item[0],
            None,
            OnLocalContent::Refuse,
        )
        .expect("edit");
    let before = changed.clone();
    assert_eq!(
        changed
            .create_derived(&derivation, new_plan(3, sunday_morning()))
            .map(|_| ()),
        Err(MassPlanError::StaleDerivation)
    );
    assert_eq!(changed, before);

    plans
        .create_derived(&derivation, new_plan(3, sunday_morning()))
        .expect("first");
    let before = plans.clone();
    assert!(
        plans
            .create_derived(&derivation, new_plan(4, sunday_morning()))
            .is_err()
    );
    assert_eq!(plans, before);
}
