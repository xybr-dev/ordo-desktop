//! T3.11 acceptance tests for which Theme each part of a plan shows, and for
//! setting the Mass Theme with its overrides.

mod common;

use common::*;
use domain::identity::{ManagedAssetId, MassItemId, ThemeId};
use domain::mass_planning::{
    MassPlanError, MassPlans, OverrideReview, ShownTheme, ThemeOwner, ThemeSource, ThemeState,
    TitleAppearance, TitleCue,
};
use domain::themes::{Background, FocalPoint, Rgb, ordo_black};

const MASS: u16 = 71;
const ARCHIVED: u16 = 72;
const MISSING: u16 = 73;
const PARISH: u16 = 74;
const STAGED: u16 = 75;
const DAMAGED: u16 = 76;

fn state(id: ThemeId) -> ThemeState {
    if id == theme(ARCHIVED) {
        ThemeState::Archived
    } else if id == theme(DAMAGED) {
        ThemeState::Unreadable
    } else if id == theme(MISSING) || id == ordo_black().id() {
        // Nobody needs to know that the built-in Theme is not stored.
        ThemeState::Missing
    } else {
        ThemeState::Available
    }
}

/// Plan 2 with a Mass Theme, an archived Theme on the Gloria and a missing one
/// on the Kyrie.
fn themed() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let plan = plan_id(2);
    let item = items_now(&plans);
    plans
        .set_mass_theme(plan, revision(20), Some(theme(MASS)), &[])
        .expect("Mass Theme");
    for (n, item, own) in [(21, item[GLORIA], ARCHIVED), (22, item[KYRIE], MISSING)] {
        plans
            .set_item_theme(plan, revision(n), item, Some(theme(own)))
            .expect("override");
    }
    plans
}

fn items_now(plans: &MassPlans) -> Vec<MassItemId> {
    ids(plans.plan(plan_id(2)).expect("plan"))
}

fn set_title(plans: &mut MassPlans, n: u16, appearance: TitleAppearance) {
    let cue = TitleCue {
        appearance,
        ..TitleCue::default()
    };
    plans
        .set_title_cue(plan_id(2), revision(n), cue)
        .expect("title");
}

fn shown(theme: ThemeId, source: ThemeSource, state: ThemeState) -> ShownTheme {
    ShownTheme {
        theme,
        source,
        state,
    }
}

fn all_shown(plans: &MassPlans) -> Vec<(ThemeOwner, ShownTheme)> {
    plans
        .plan(plan_id(2))
        .expect("plan")
        .shown_themes(theme(PARISH), state)
}

#[test]
fn the_title_and_every_item_say_which_theme_they_show_and_where_it_comes_from() {
    let mut plans = themed();
    set_title(&mut plans, 23, TitleAppearance::Theme(ordo_black().id()));
    let item = items_now(&plans);
    let of_mass = shown(theme(MASS), ThemeSource::MassTheme, ThemeState::Available);
    let own = |id, state| shown(id, ThemeSource::Override, state);
    assert_eq!(
        all_shown(&plans),
        [
            (
                ThemeOwner::TitleCue,
                own(ordo_black().id(), ThemeState::Available)
            ),
            (ThemeOwner::Item(item[ENTRANCE]), of_mass),
            (
                ThemeOwner::Item(item[GLORIA]),
                own(theme(ARCHIVED), ThemeState::Archived)
            ),
            (
                ThemeOwner::Item(item[KYRIE]),
                own(theme(MISSING), ThemeState::Missing)
            ),
            (ThemeOwner::Item(item[FIRST_READING]), of_mass),
            (ThemeOwner::Item(item[PSALM]), of_mass),
            (ThemeOwner::Item(item[GOSPEL]), of_mass),
        ]
    );
}

#[test]
fn a_plan_without_a_mass_theme_shows_the_parish_default_there_is_now() {
    let mut plans = themed();
    let picture = Background::Image {
        asset: ManagedAssetId::from_entity(entity(80)),
        focal: FocalPoint::new(50, 50).expect("focal"),
        overlay: None,
        fallback: Rgb { r: 0, g: 0, b: 0 },
    };
    // Its own picture is no Theme.
    set_title(&mut plans, 23, TitleAppearance::Background(picture));
    plans
        .set_mass_theme(plan_id(2), revision(24), None, &[])
        .expect("none");
    let plan = plans.plan(plan_id(2)).expect("plan");
    for (default, found) in [
        (theme(PARISH), ThemeState::Available),
        (theme(DAMAGED), ThemeState::Unreadable),
        (ordo_black().id(), ThemeState::Available),
    ] {
        let title = plan.shown_themes(default, state)[0];
        let expected = shown(default, ThemeSource::ParishDefault, found);
        assert_eq!(title, (ThemeOwner::TitleCue, expected));
    }
}

#[test]
fn a_review_compares_each_override_with_what_would_be_inherited_and_changes_nothing() {
    let mut plans = themed();
    set_title(&mut plans, 23, TitleAppearance::Theme(theme(STAGED)));
    let before = plans.clone();
    let item = items_now(&plans);
    let plan = plans.plan(plan_id(2)).expect("plan");
    let review = |mass| plan.review_theme_overrides(mass, theme(PARISH), state);
    let expected = |inherited| {
        [
            (ThemeOwner::TitleCue, STAGED, ThemeState::Available),
            (
                ThemeOwner::Item(item[GLORIA]),
                ARCHIVED,
                ThemeState::Archived,
            ),
            (ThemeOwner::Item(item[KYRIE]), MISSING, ThemeState::Missing),
        ]
        .map(|(owner, own, state)| OverrideReview {
            owner,
            now: shown(theme(own), ThemeSource::Override, state),
            inherited,
        })
    };
    // Also listed when both are the same Theme.
    let staged = shown(theme(STAGED), ThemeSource::MassTheme, ThemeState::Available);
    assert_eq!(review(Some(theme(STAGED))), expected(staged));
    let default = shown(
        theme(PARISH),
        ThemeSource::ParishDefault,
        ThemeState::Available,
    );
    assert_eq!(review(None), expected(default));
    assert_eq!(plans, before);
}

#[test]
fn a_new_mass_theme_and_the_removed_overrides_are_one_revision() {
    let mut plans = themed();
    set_title(&mut plans, 23, TitleAppearance::Theme(theme(STAGED)));
    let item = items_now(&plans);
    let kept = ThemeOwner::Item(item[GLORIA]);
    let before = all_shown(&plans);
    let review = plans
        .plan(plan_id(2))
        .expect("plan")
        .review_theme_overrides(Some(theme(STAGED)), theme(PARISH), state);
    let removed = [ThemeOwner::Item(item[KYRIE]), ThemeOwner::TitleCue];
    plans
        .set_mass_theme(plan_id(2), revision(24), Some(theme(STAGED)), &removed)
        .expect("apply");

    let plan = plans.plan(plan_id(2)).expect("plan");
    assert_eq!(plan.revision(), revision(24));
    assert_eq!(plan.details().theme, Some(theme(STAGED)));
    // Inheritance comes back; the Mass Theme is not copied.
    assert_eq!(items(plan)[KYRIE].theme(), None);
    assert_eq!(plan.title_cue().appearance, TitleAppearance::Inherit);
    let after = all_shown(&plans);
    assert_eq!(after[1 + GLORIA], before[1 + GLORIA]);
    // The review said what each would show.
    for entry in review {
        let expected = if entry.owner == kept {
            entry.now
        } else {
            entry.inherited
        };
        assert!(after.contains(&(entry.owner, expected)));
    }

    // They follow the next Mass Theme too.
    plans
        .set_mass_theme(plan_id(2), revision(25), Some(theme(MASS)), &[])
        .expect("again");
    let of_mass = shown(theme(MASS), ThemeSource::MassTheme, ThemeState::Available);
    assert_eq!(all_shown(&plans)[1 + KYRIE].1, of_mass);
}

#[test]
fn the_same_mass_theme_with_no_override_removed_makes_no_revision() {
    let mut plans = themed();
    let before = plans.clone();
    plans
        .set_mass_theme(plan_id(2), revision(24), Some(theme(MASS)), &[])
        .expect("nothing to do");
    assert_eq!(plans, before);
}

#[test]
fn naming_something_without_an_override_changes_nothing() {
    let mut plans = themed();
    let item = items_now(&plans);
    let before = plans.clone();
    let kyrie = ThemeOwner::Item(item[KYRIE]);
    let entrance = ThemeOwner::Item(item[ENTRANCE]);
    for (named, none) in [
        ([kyrie, entrance], entrance),
        ([kyrie, ThemeOwner::TitleCue], ThemeOwner::TitleCue),
        ([kyrie, kyrie], kyrie),
    ] {
        assert_eq!(
            plans.set_mass_theme(plan_id(2), revision(24), Some(theme(STAGED)), &named),
            Err(MassPlanError::NoThemeOverride(none))
        );
        assert_eq!(plans, before);
    }
    let unknown = [ThemeOwner::Item(item_id(999))];
    assert_eq!(
        plans.set_mass_theme(plan_id(2), revision(24), None, &unknown),
        Err(MassPlanError::UnknownItem(item_id(999)))
    );
    assert_eq!(plans, before);
}
