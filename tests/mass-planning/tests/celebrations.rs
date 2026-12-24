//! T3.6 acceptance tests for Celebrations, through the public Interface.

mod common;

use common::*;
use domain::mass_planning::{
    CelebrationContext, CelebrationDetails, LiturgicalColor, LiturgicalDay, MassPlanError,
    MassPlans, Season,
};

fn create(plans: &mut MassPlans, n: u16, details: CelebrationDetails) -> Result<(), MassPlanError> {
    plans
        .create_celebration(celebration_id(n), revision(n), details)
        .map(|_| ())
}

#[test]
fn a_celebration_needs_only_a_date_and_a_title_and_may_have_no_plans() {
    let mut plans = MassPlans::new();
    create(&mut plans, 1, details(SUNDAY, "Holy Family", None)).expect("celebration");
    let celebration = plans.celebration(celebration_id(1)).expect("kept");
    assert_eq!(celebration.details().date, date(SUNDAY));
    assert_eq!(celebration.details().title, "Holy Family");
    assert_eq!(celebration.revision(), revision(1));
    assert_eq!(plans.plans_of(celebration_id(1)).count(), 0);
}

#[test]
fn a_celebration_keeps_its_season_color_day_and_tags_as_authored() {
    let mut plans = MassPlans::new();
    let wanted = CelebrationDetails {
        season: Some(Season::Lent),
        color: Some(LiturgicalColor::Rose),
        day: Some(LiturgicalDay::Solemnity),
        tags: vec!["  Fiesta ".into(), "school Mass".into()],
        ..CelebrationDetails::new(date(SUNDAY), " Laetare ")
    };
    create(&mut plans, 1, wanted.clone()).expect("celebration");
    assert_eq!(
        plans
            .celebration(celebration_id(1))
            .expect("kept")
            .details(),
        &wanted
    );
}

#[test]
fn a_blank_title_a_blank_tag_and_a_repeated_tag_are_refused() {
    let mut plans = MassPlans::new();
    assert_eq!(
        create(&mut plans, 1, details(SUNDAY, "  ", None)),
        Err(MassPlanError::BlankTitle)
    );
    let tagged = |tags: &[&str]| CelebrationDetails {
        tags: tags.iter().map(|&tag| tag.to_owned()).collect(),
        ..details(SUNDAY, "Feast", None)
    };
    assert_eq!(
        create(&mut plans, 1, tagged(&[" "])),
        Err(MassPlanError::BlankTag)
    );
    assert_eq!(
        create(&mut plans, 1, tagged(&["School Mass", " school   mass "])),
        Err(MassPlanError::DuplicateTag)
    );
    assert_eq!(plans, MassPlans::new());
}

#[test]
fn a_celebration_identity_is_used_once() {
    let mut plans = plans_with_a_sunday();
    let before = plans.clone();
    assert_eq!(
        create(&mut plans, 1, details(SUNDAY, "Other", None)),
        Err(MassPlanError::DuplicateCelebration(celebration_id(1)))
    );
    assert_eq!(plans, before);
}

#[test]
fn the_rule_context_takes_the_given_values_or_sunday_from_the_date() {
    let mut plans = MassPlans::new();
    let context = |plans: &MassPlans, n| {
        plans
            .celebration(celebration_id(n))
            .expect("celebration")
            .context()
    };
    create(&mut plans, 1, details(SUNDAY, "A", Some(Season::Advent))).expect("one");
    create(&mut plans, 2, details(SATURDAY, "B", None)).expect("two");
    let solemnity = CelebrationDetails {
        day: Some(LiturgicalDay::Solemnity),
        ..details(SUNDAY, "C", None)
    };
    create(&mut plans, 3, solemnity).expect("three");

    assert_eq!(
        context(&plans, 1),
        CelebrationContext {
            day: Some(LiturgicalDay::Sunday),
            season: Some(Season::Advent)
        }
    );
    assert_eq!(context(&plans, 2), CelebrationContext::default());
    assert_eq!(context(&plans, 3).day, Some(LiturgicalDay::Solemnity));
}

#[test]
fn an_edit_needs_a_new_revision_and_a_valid_celebration() {
    let mut plans = plans_with_a_sunday();
    let before = plans.clone();
    let renamed = details(SUNDAY, "Renamed", None);
    assert_eq!(
        plans.edit_celebration(celebration_id(1), revision(1), renamed.clone()),
        Err(MassPlanError::RevisionUnchanged)
    );
    assert_eq!(
        plans.edit_celebration(celebration_id(1), revision(2), details(SUNDAY, " ", None)),
        Err(MassPlanError::BlankTitle)
    );
    assert_eq!(
        plans.edit_celebration(celebration_id(9), revision(2), renamed.clone()),
        Err(MassPlanError::UnknownCelebration(celebration_id(9)))
    );
    assert_eq!(plans, before);

    let touched = plans.edit_celebration(celebration_id(1), revision(2), renamed);
    assert_eq!(touched, Ok(vec![]));
    let celebration = plans.celebration(celebration_id(1)).expect("kept");
    assert_eq!(celebration.details().title, "Renamed");
    assert_eq!(celebration.revision(), revision(2));
}
