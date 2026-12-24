//! T3.6 acceptance tests for making and editing Mass plans.

mod common;

use common::*;
use domain::identity::ManagedAssetId;
use domain::mass_planning::{
    HeaderChoice, MassPlanError, MassPlans, OnLocalContent, Outcome, Override, PlanDetails,
    PlanField, PlanItem, ReadingContent, ScheduleError, TitleAppearance, TitleCue,
};
use domain::mass_sections::{SectionError, SectionPlacement};
use domain::themes::{Background, FocalPoint, Rgb};

#[test]
fn a_plan_from_a_template_copies_its_structure_headers_language_and_parish_defaults() {
    let mut plans = plans_with_a_sunday();
    let template = cebuano();
    from_template(&mut plans, 2, &template);
    let plan = plans.plan(plan_id(2)).expect("plan");

    assert_eq!(plan.celebration(), celebration_id(1));
    assert_eq!(plan.language(), "Cebuano");
    assert_eq!(plan.schedule(), sunday_morning());
    assert_eq!(plan.revision(), revision(2));
    assert_eq!(plan.details().presider.as_deref(), Some("Fr. Ramon"));
    assert_eq!(plan.details().location.as_deref(), Some("Main church"));
    assert_eq!(plan.details().notes, None);
    assert_eq!(plan.details().theme, None);
    assert_eq!(
        plan.details().response_header.as_deref(),
        Some("Cebuano response")
    );
    assert_eq!(
        plan.details().psalm_header.as_deref(),
        Some("Cebuano psalm")
    );
    let provenance = plan.template().expect("provenance");
    assert_eq!(provenance.template, template.id());
    assert_eq!(provenance.revision, template.revision());
    let titles: Vec<_> = items(plan)
        .iter()
        .map(|item| item.title().for_operator())
        .collect();
    assert_eq!(
        titles,
        [
            "Entrance",
            "Gloria",
            "Kyrie",
            "First Reading",
            "Psalm",
            "Gospel"
        ]
    );
    let template_ids: Vec<_> = template.sections().sections()[0]
        .items()
        .iter()
        .map(|item| item.id())
        .collect();
    assert!(ids(plan).iter().all(|id| !template_ids.contains(id)));
    assert_ne!(
        plan.sections().sections()[0].id(),
        template.sections().sections()[0].id()
    );
    assert!(items(plan).iter().all(|item| {
        item.arrangement().is_none()
            && item.theme().is_none()
            && item
                .header()
                .is_none_or(|header| *header == HeaderChoice::Inherit)
            && !item.needs_review()
    }));
    assert_eq!(
        items(plan)[GLORIA].inclusion().effective(),
        Outcome::Included
    );
}

#[test]
fn an_empty_plan_has_the_six_default_sections_and_the_parish_defaults() {
    let mut plans = plans_with_a_sunday();
    plans
        .create_empty(
            celebration_id(1),
            new_plan(2, sunday_morning()),
            "latin",
            &parish(),
            source(2000),
        )
        .expect("plan");
    let plan = plans.plan(plan_id(2)).expect("plan");
    assert_eq!(plan.language(), "Latin");
    assert_eq!(plan.sections().sections().len(), 6);
    assert!(items(plan).is_empty());
    assert_eq!(plan.template(), None);
    assert_eq!(plan.details().presider.as_deref(), Some("Fr. Ramon"));
    assert_eq!(plan.details().response_header, None);
}

#[test]
fn creation_refuses_bad_input_and_changes_nothing() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let before = plans.clone();
    let mut empty = |celebration, new, language: &str, start| {
        plans
            .create_empty(celebration, new, language, &parish(), source(start))
            .map(|_| ())
    };
    let new = new_plan(3, sunday_morning());
    assert_eq!(
        empty(celebration_id(9), new.clone(), "Latin", 3000),
        Err(MassPlanError::UnknownCelebration(celebration_id(9)))
    );
    assert_eq!(
        empty(
            celebration_id(1),
            new_plan(2, sunday_morning()),
            "Latin",
            3000
        ),
        Err(MassPlanError::DuplicatePlan(plan_id(2)))
    );
    assert_eq!(
        empty(celebration_id(1), new.clone(), "Ilonggo", 3000),
        Err(MassPlanError::UnlistedLanguage("Ilonggo".into()))
    );
    // Plan 2 holds the identities after 2000.
    assert!(matches!(
        empty(celebration_id(1), new.clone(), "Latin", 2000),
        Err(MassPlanError::Section(SectionError::DuplicateSection(_)))
    ));
    let mut blank = parish();
    blank.location = Some("  ".into());
    assert_eq!(
        plans
            .create_empty(
                celebration_id(1),
                new.clone(),
                "Latin",
                &blank,
                source(3000)
            )
            .map(|_| ()),
        Err(MassPlanError::BlankField(PlanField::Location))
    );
    assert_eq!(plans, before);
}

#[test]
fn an_archived_template_is_refused() {
    use domain::mass_planning::HydrateTemplate;
    use domain::mass_planning::MassTemplates;
    let template = cebuano();
    let mut stored = HydrateTemplate::from(&template);
    stored.fallback = false;
    stored.archived = true;
    let library = MassTemplates::hydrate(vec![stored], vec![]).expect("library");
    let archived = library.template(template.id()).expect("template");
    let mut plans = plans_with_a_sunday();
    let before = plans.clone();
    assert_eq!(
        plans
            .create_from_template(
                celebration_id(1),
                new_plan(2, sunday_morning()),
                archived,
                &parish(),
                &latest(),
                source(2000),
            )
            .map(|_| ()),
        Err(MassPlanError::ArchivedTemplate(template.id()))
    );
    assert_eq!(plans, before);
}

#[test]
fn a_schedule_is_the_celebration_day_or_the_confirmed_evening_before() {
    // A Celebration on 1 March after a leap day, and one on 1 January.
    for (day, eve, other) in [
        ("2028-03-01", "2028-02-29", "2028-02-28"),
        ("2027-03-01", "2027-02-28", "2027-02-27"),
        ("2027-01-01", "2026-12-31", "2026-12-30"),
    ] {
        let mut plans = MassPlans::new();
        plans
            .create_celebration(celebration_id(1), revision(1), details(day, "Day", None))
            .expect("celebration");
        let mut make = |n: u16, schedule| {
            plans
                .create_empty(
                    celebration_id(1),
                    new_plan(n, schedule),
                    "English",
                    &parish(),
                    source(n * 1000),
                )
                .map(|_| ())
        };
        let refused = |error| Err(MassPlanError::Schedule(error));
        assert_eq!(make(2, schedule(day, "09:00", false)), Ok(()));
        assert_eq!(make(3, schedule(eve, "18:00", true)), Ok(()));
        assert_eq!(
            make(4, schedule(eve, "18:00", false)),
            refused(ScheduleError::PrecedingDayUnconfirmed)
        );
        assert_eq!(
            make(4, schedule(day, "18:00", true)),
            refused(ScheduleError::AnticipatedOnTheDay)
        );
        for anticipated in [false, true] {
            assert_eq!(
                make(4, schedule(other, "18:00", anticipated)),
                refused(ScheduleError::OtherDay)
            );
        }
    }
}

#[test]
fn a_plan_is_rescheduled_only_to_an_allowed_day() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let before = plans.clone();
    assert_eq!(
        plans.reschedule(plan_id(2), revision(3), schedule(SATURDAY, "18:00", false)),
        Err(MassPlanError::Schedule(
            ScheduleError::PrecedingDayUnconfirmed
        ))
    );
    assert_eq!(
        plans.reschedule(plan_id(2), revision(2), schedule(SATURDAY, "18:00", true)),
        Err(MassPlanError::RevisionUnchanged)
    );
    assert_eq!(plans, before);
    plans
        .reschedule(plan_id(2), revision(3), schedule(SATURDAY, "18:00", true))
        .expect("reschedule");
    let plan = plans.plan(plan_id(2)).expect("plan");
    assert_eq!(plan.schedule(), schedule(SATURDAY, "18:00", true));
    assert_eq!(plan.revision(), revision(3));
}

#[test]
fn details_are_replaced_and_present_text_is_not_blank() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let before = plans.clone();
    let wanted = PlanDetails {
        choir: Some(choir(5)),
        presider: Some(" Bishop  Cruz ".into()),
        location: None,
        notes: Some("Line one\nline two".into()),
        theme: Some(theme(6)),
        response_header: Some("TUBAG:".into()),
        psalm_header: None,
    };
    let blank = |change: fn(&mut PlanDetails)| {
        let mut details = wanted.clone();
        change(&mut details);
        details
    };
    for (field, details) in [
        (
            PlanField::Presider,
            blank(|d| d.presider = Some(" ".into())),
        ),
        (PlanField::Location, blank(|d| d.location = Some("".into()))),
        (PlanField::Notes, blank(|d| d.notes = Some("\n".into()))),
        (
            PlanField::ResponseHeader,
            blank(|d| d.response_header = Some(" ".into())),
        ),
        (
            PlanField::PsalmHeader,
            blank(|d| d.psalm_header = Some(" ".into())),
        ),
    ] {
        assert_eq!(
            plans.edit_details(plan_id(2), revision(3), details),
            Err(MassPlanError::BlankField(field))
        );
    }
    assert_eq!(plans, before);
    plans
        .edit_details(plan_id(2), revision(3), wanted.clone())
        .expect("details");
    assert_eq!(plans.plan(plan_id(2)).expect("plan").details(), &wanted);
}

#[test]
fn the_title_cue_is_enabled_and_follows_the_celebration_until_overridden() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let cue = plans.plan(plan_id(2)).expect("plan").title_cue().clone();
    assert!(cue.enabled);
    assert_eq!(cue.title, None);
    assert_eq!(cue.appearance, TitleAppearance::Inherit);
    assert_eq!(plans.title_of(plan_id(2)), Ok("Holy Family"));

    let image = Background::Image {
        asset: ManagedAssetId::from_entity(entity(8)),
        focal: FocalPoint::new(50, 50).expect("focal"),
        overlay: None,
        fallback: Rgb::BLACK,
    };
    let before = plans.clone();
    let solid = TitleCue {
        appearance: TitleAppearance::Background(Background::Solid(Rgb::BLACK)),
        ..cue.clone()
    };
    assert_eq!(
        plans.set_title_cue(plan_id(2), revision(3), solid),
        Err(MassPlanError::TitleBackgroundNotImage)
    );
    let blank = TitleCue {
        title: Some(" ".into()),
        ..cue.clone()
    };
    assert_eq!(
        plans.set_title_cue(plan_id(2), revision(3), blank),
        Err(MassPlanError::BlankField(PlanField::CueTitle))
    );
    assert_eq!(plans, before);

    let own = TitleCue {
        enabled: false,
        title: Some("Pista sa Pamilya".into()),
        appearance: TitleAppearance::Background(image),
    };
    plans
        .set_title_cue(plan_id(2), revision(3), own.clone())
        .expect("cue");
    assert_eq!(plans.plan(plan_id(2)).expect("plan").title_cue(), &own);
    assert_eq!(plans.title_of(plan_id(2)), Ok("Pista sa Pamilya"));
}

#[test]
fn slots_take_their_own_kind_of_content() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    let before = plans.clone();
    let song = Some(arrangement(1));
    for position in [ENTRANCE, KYRIE] {
        let filled = passage(Some("Jn 1"), Some("text"));
        assert_eq!(
            plans.set_reading(plan_id(2), revision(3), item[position], filled),
            Err(MassPlanError::ContentNotAllowed(item[position]))
        );
    }
    for position in [GOSPEL, KYRIE] {
        assert_eq!(
            plans.choose_arrangement(
                plan_id(2),
                revision(3),
                item[position],
                song,
                OnLocalContent::Refuse
            ),
            Err(MassPlanError::ContentNotAllowed(item[position]))
        );
    }
    assert_eq!(
        plans.set_reading(
            plan_id(2),
            revision(3),
            item_id(9),
            ReadingContent::default()
        ),
        Err(MassPlanError::UnknownItem(item_id(9)))
    );
    assert_eq!(plans, before);

    plans
        .choose_arrangement(
            plan_id(2),
            revision(3),
            item[ENTRANCE],
            song,
            OnLocalContent::Refuse,
        )
        .expect("song");
    let text = passage(
        Some(" Jn 1:1 "),
        Some("  In the beginning\n\nwas the Word "),
    );
    plans
        .set_reading(plan_id(2), revision(4), item[GOSPEL], text.clone())
        .expect("reading");
    let plan = plans.plan(plan_id(2)).expect("plan");
    assert_eq!(items(plan)[ENTRANCE].arrangement(), song);
    assert_eq!(reading_of(items(plan)[GOSPEL]), &text);
    plans
        .set_reading(
            plan_id(2),
            revision(5),
            item[GOSPEL],
            ReadingContent::default(),
        )
        .expect("clear");
    let plan = plans.plan(plan_id(2)).expect("plan");
    assert!(items(plan)[GOSPEL].content().is_empty());
}

#[test]
fn only_responses_and_the_psalm_choose_a_header() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    let shown = (revision(9000), &HeaderChoice::Inherit);
    let header = |plans: &MassPlans, id| {
        plans
            .plan(plan_id(2))
            .expect("plan")
            .header_for(id, (id == item[KYRIE]).then_some(shown))
            .expect("header")
            .map(str::to_owned)
    };
    assert_eq!(
        header(&plans, item[KYRIE]).as_deref(),
        Some("Cebuano response")
    );
    assert_eq!(
        header(&plans, item[PSALM]).as_deref(),
        Some("Cebuano psalm")
    );
    assert_eq!(header(&plans, item[GOSPEL]), None);

    let before = plans.clone();
    for position in [ENTRANCE, GOSPEL] {
        for choice in [HeaderChoice::Hide, HeaderChoice::Own("X".into())] {
            assert_eq!(
                plans.set_header_choice(plan_id(2), revision(3), item[position], choice),
                Err(MassPlanError::HeaderNotAllowed(item[position]))
            );
        }
    }
    assert_eq!(
        plans.set_header_choice(
            plan_id(2),
            revision(3),
            item[KYRIE],
            HeaderChoice::Own(" ".into())
        ),
        Err(MassPlanError::BlankField(PlanField::HeaderText))
    );
    assert_eq!(plans, before);

    plans
        .set_header_choice(plan_id(2), revision(3), item[KYRIE], HeaderChoice::Hide)
        .expect("hide");
    plans
        .set_header_choice(
            plan_id(2),
            revision(4),
            item[PSALM],
            HeaderChoice::Own("Salmo".into()),
        )
        .expect("own");
    assert_eq!(header(&plans, item[KYRIE]), None);
    assert_eq!(header(&plans, item[PSALM]).as_deref(), Some("Salmo"));
}

#[test]
fn item_themes_and_overrides_are_set_and_cleared() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let item = ids(plans.plan(plan_id(2)).expect("plan"));
    plans
        .set_item_theme(plan_id(2), revision(3), item[KYRIE], Some(theme(4)))
        .expect("theme");
    plans
        .set_override(plan_id(2), revision(4), item[GLORIA], Some(Override::Omit))
        .expect("omit");
    let plan = plans.plan(plan_id(2)).expect("plan");
    assert_eq!(items(plan)[KYRIE].theme(), Some(theme(4)));
    let gloria = items(plan)[GLORIA].inclusion();
    assert_eq!(gloria.effective(), Outcome::Omitted);
    assert_eq!(gloria.automatic().outcome, Outcome::Included);
    assert_eq!(plan.revision(), revision(4));
    plans
        .set_item_theme(plan_id(2), revision(5), item[KYRIE], None)
        .expect("inherit");
    let plan = plans.plan(plan_id(2)).expect("plan");
    assert_eq!(items(plan)[KYRIE].theme(), None);
}

#[test]
fn sections_and_items_are_edited_and_identities_stay_with_their_plan_forever() {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    from_template(&mut plans, 3, &cebuano());
    let first = plans.plan(plan_id(2)).expect("plan").clone();
    let section = first.sections().sections()[0].id();
    let removed: PlanItem = items(&first)[KYRIE].clone();
    plans
        .edit_sections(plan_id(2), revision(4), &latest(), |sections| {
            sections.add_section(SectionPlacement::Below(section), section_id(70), "Extra")?;
            sections.remove_item(removed.id()).map(|_| ())
        })
        .expect("edit");
    assert_eq!(items(plans.plan(plan_id(2)).expect("plan")).len(), 5);

    // The removed item still belongs to plan 2.
    let other_section = plans.plan(plan_id(3)).expect("plan").sections().sections()[0].id();
    let before = plans.clone();
    assert_eq!(
        plans.edit_sections(plan_id(3), revision(5), &latest(), |sections| {
            sections.add_item(other_section, 0, removed.clone())
        }),
        Err(MassPlanError::Section(SectionError::DuplicateItem(
            removed.id()
        )))
    );
    assert_eq!(
        plans.edit_sections(plan_id(3), revision(5), &latest(), |sections| {
            sections.add_section(
                SectionPlacement::Below(other_section),
                section_id(70),
                "Two",
            )
        }),
        Err(MassPlanError::Section(SectionError::DuplicateSection(
            section_id(70)
        )))
    );
    // A failing edit keeps none of its earlier steps.
    assert_eq!(
        plans.edit_sections(plan_id(3), revision(5), &latest(), |sections| {
            sections.rename_section(other_section, "Renamed")?;
            sections.remove_item(item_id(9)).map(|_| ())
        }),
        Err(MassPlanError::Section(SectionError::UnknownItem(item_id(
            9
        ))))
    );
    assert_eq!(plans, before);

    // Its own plan may take it back.
    plans
        .edit_sections(plan_id(2), revision(6), &latest(), |sections| {
            sections.add_item(section, 0, removed.clone())
        })
        .expect("back");
}
