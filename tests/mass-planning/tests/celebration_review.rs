//! T3.10e acceptance tests: a change to shared Celebration fields is reviewed
//! before it is saved, and does what the review said.

mod common;

use common::*;
use domain::identity::Timestamp;
use domain::mass_planning::{
    CelebrationDetails, CelebrationReview, ChosenSong, CueOutput, Finding, ItemContent,
    LibraryContent, LiturgicalColor, LiturgicalDay, MassPlan, MassPlanError, MassPlans, MassReview,
    Outcome, Override, PlanRecord, Projected, Reason, ScheduleError, Season, SharedField,
    ShownArrangement, TitleCue,
};
use domain::song_library::ArrangementLyrics;

const CHOSEN: u16 = 2;
const PLAIN: u16 = 3;
const EVENING: u16 = 4;
const ARCHIVED: u16 = 5;
/// The day the reviews are made: the Celebration's own.
const TODAY: &str = SUNDAY;

/// The Gloria that Lent omits and the Creed that only Sundays have, in four
/// Masses: one with both chosen by hand, typed words, a customized Song and a
/// title of its own; one as made; one of the evening before; one archived.
fn parish_with_masses() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    let items = vec![
        song_slot(510, "Entrance", omit_in_lent()),
        song_slot(511, "Creed", only_on_sundays()),
        reading_slot(512, "Gospel", domain::mass_planning::ReadingRole::Gospel),
    ];
    let template = template(500, "Cebuano", items);
    for (n, held) in [
        (CHOSEN, sunday_morning()),
        (PLAIN, sunday_morning()),
        (EVENING, schedule(SATURDAY, "18:00", true)),
        (ARCHIVED, sunday_morning()),
    ] {
        plans
            .create_from_template(
                celebration_id(1),
                new_plan(n, held),
                &template,
                &parish(),
                &latest(),
                source(n * 1000),
            )
            .expect("plan");
    }
    let item = ids(plans.plan(plan_id(CHOSEN)).expect("plan"));
    let chosen = plan_id(CHOSEN);
    plans
        .choose_arrangement(
            chosen,
            revision(20),
            item[0],
            Some(arrangement(1)),
            domain::mass_planning::OnLocalContent::Refuse,
        )
        .expect("song");
    let copy = ShownArrangement {
        arrangement: arrangement(1),
        revision: revision(800),
        lyrics: ArrangementLyrics {
            sections: Vec::new(),
            sequence: Vec::new(),
        },
    };
    plans
        .customize_song(chosen, revision(21), item[0], copy)
        .expect("copy");
    plans
        .set_override(chosen, revision(22), item[0], Some(Override::Include))
        .expect("include");
    plans
        .set_override(chosen, revision(23), item[1], Some(Override::Omit))
        .expect("omit");
    let typed = passage(Some("Lk 2:22"), Some("Sa pag-abot sa panahon"));
    plans
        .set_reading(chosen, revision(24), item[2], typed)
        .expect("reading");
    let own = TitleCue {
        title: Some("Our own title".to_owned()),
        ..TitleCue::default()
    };
    plans
        .set_title_cue(chosen, revision(25), own)
        .expect("title");
    plans
        .archive_plan(plan_id(ARCHIVED), Timestamp::from_millis(1))
        .expect("archive");
    plans
}

fn now(plans: &MassPlans) -> CelebrationDetails {
    let celebration = plans.celebration(celebration_id(1)).expect("celebration");
    celebration.details().clone()
}

fn review(plans: &MassPlans, change: impl FnOnce(&mut CelebrationDetails)) -> CelebrationReview {
    let mut details = now(plans);
    change(&mut details);
    plans
        .review_celebration(celebration_id(1), details, date(TODAY))
        .expect("review")
}

/// Whether History lists a Mass on [`TODAY`].
fn is_listed_as_past(plans: &MassPlans, n: u16) -> bool {
    let history = plans.grouped(date(TODAY)).history;
    let mut listed = history.iter().flat_map(|group| &group.plans);
    listed.any(|plan| *plan == plan_id(n))
}

fn of(review: &CelebrationReview, n: u16) -> &MassReview {
    let mut masses = review.masses.iter();
    masses.find(|mass| mass.plan == plan_id(n)).expect("Mass")
}

/// The date and title a Mass's title Cue shows.
fn title_shown(plans: &MassPlans, plan: &MassPlan) -> Option<String> {
    let library = LibraryContent::default();
    let cues = plans.cues(plan.id(), &library).expect("cues");
    cues.iter().find_map(|cue| match &cue.output {
        CueOutput::Project(Projected::CelebrationTitle { title, date }) => {
            Some(format!("{title} {date}"))
        }
        _ => None,
    })
}

/// The new result a Mass is found to have for each item, and its misfit.
fn found(plans: &MassPlans, n: u16) -> (Option<ScheduleError>, Vec<Finding>) {
    let findings = plans.findings(plan_id(n)).expect("findings");
    let misfit = findings.iter().find_map(|finding| match finding {
        Finding::ScheduleMismatch(why) => Some(*why),
        _ => None,
    });
    let ruled = findings.into_iter();
    let ruled = ruled.filter(|finding| matches!(finding, Finding::RuleChanged { .. }));
    (misfit, ruled.collect())
}

type Change = (&'static str, fn(&mut CelebrationDetails));

const CHANGES: [Change; 12] = [
    ("nothing", |_| {}),
    ("Lent", |details| details.season = Some(Season::Lent)),
    ("no season", |details| details.season = None),
    ("another season", |details| {
        details.season = Some(Season::Easter)
    }),
    ("weekday", |details| {
        details.day = Some(LiturgicalDay::Weekday)
    }),
    ("solemnity in Lent", |details| {
        details.day = Some(LiturgicalDay::Solemnity);
        details.season = Some(Season::Lent);
    }),
    ("color", |details| {
        details.color = Some(LiturgicalColor::Violet)
    }),
    ("title", |details| {
        details.title = "Another title".to_owned()
    }),
    ("a day earlier", |details| details.date = date(SATURDAY)),
    ("a week later", |details| details.date = date("2027-01-03")),
    ("tags", |details| details.add_tag("Fiesta").expect("tag")),
    ("everything", |details| {
        details.date = date("2027-02-17");
        details.title = "Ash Wednesday".to_owned();
        details.season = Some(Season::Lent);
        details.color = Some(LiturgicalColor::Violet);
        details.day = Some(LiturgicalDay::Weekday);
        details.add_tag("Fasting").expect("tag");
    }),
];

#[test]
fn saving_a_reviewed_change_does_exactly_what_the_review_said_and_changes_no_plan() {
    // Also from Lent, where the Masses hold results the rules no longer give.
    for start in [Season::Christmas, Season::Lent] {
        for (name, change) in CHANGES {
            let mut plans = parish_with_masses();
            let mut details = now(&plans);
            details.season = Some(start);
            let id = celebration_id(1);
            plans
                .edit_celebration(id, revision(90), details)
                .expect("start");
            let untouched = plans.clone();
            let review = review(&plans, change);
            assert_eq!(plans, untouched, "{name}: a review changes nothing");
            assert_eq!(review.revision, revision(90));
            let after = plans.after_review(&review).expect("after");

            let listed: Vec<_> = review.masses.iter().map(|mass| mass.plan).collect();
            assert_eq!(listed, [CHOSEN, PLAIN, EVENING].map(plan_id), "{name}");
            let mut edited = plans.clone();
            let touched = edited
                .edit_celebration(id, revision(91), review.details.clone())
                .expect("edit");
            assert_eq!(edited.plans().collect::<Vec<_>>(), {
                plans.plans().collect::<Vec<_>>()
            });
            assert_eq!(now(&edited), review.details);

            for n in [CHOSEN, PLAIN, EVENING] {
                let mass = of(&review, n);
                let (misfit, ruled) = found(&edited, n);
                assert_eq!(mass.misfit_before, found(&plans, n).0, "{name} {n}");
                assert_eq!(mass.misfit_after, misfit, "{name} {n}");
                let plan = edited.plan(plan_id(n)).expect("plan");
                for each in &mass.rules {
                    let item = plan.sections().item(each.item).expect("item");
                    assert_eq!(item.inclusion(), each.held, "{name} {n}");
                    let said = ruled.contains(&Finding::RuleChanged {
                        item: each.item,
                        now: each.after,
                    });
                    let differs = each.after.outcome != each.held.automatic().outcome;
                    assert_eq!(said, differs, "{name} {n}");
                }
                // A result that was already there is not told as new.
                let known = found(&plans, n).1;
                let new = ruled.iter().filter(|each| !known.contains(each));
                for each in new {
                    let Finding::RuleChanged { item, now } = each else {
                        continue;
                    };
                    let mut said = mass.rules.iter();
                    assert!(said.any(|said| said.item == *item && said.after == *now));
                }
                let retitled = title_shown(&plans, plan) != title_shown(&edited, plan);
                assert_eq!(!mass.title_cue.is_empty(), retitled, "{name} {n}");
                assert_eq!(after.findings(plan_id(n)), edited.findings(plan_id(n)));
                let is_touched = touched.contains(&plan_id(n));
                let was = is_listed_as_past(&plans, n);
                let is = is_listed_as_past(&edited, n);
                assert_eq!((mass.past_before, mass.past_after), (was, is), "{name} {n}");
                let affected = is_touched || retitled || was != is;
                assert_eq!(affected, mass.is_affected(), "{name} {n}");
            }
        }
    }
}

#[test]
fn a_season_tells_what_the_rule_said_and_says_and_keeps_what_was_chosen_by_hand() {
    let plans = parish_with_masses();
    let review = review(&plans, |details| details.season = Some(Season::Lent));
    assert_eq!(review.fields, [SharedField::Season]);
    for (n, operator) in [(CHOSEN, Some(Override::Include)), (PLAIN, None)] {
        let [entrance] = of(&review, n).rules[..] else {
            panic!("one item");
        };
        assert_eq!(entrance.before.outcome, Outcome::Included);
        assert_eq!(entrance.after.outcome, Outcome::Omitted);
        let lent = Reason::Matched {
            day: None,
            season: Some(Season::Lent),
        };
        assert_eq!(entrance.after.reason, lent);
        assert_eq!(entrance.held.operator(), operator);
        assert_eq!(entrance.held.effective(), Outcome::Included);
    }
}

#[test]
fn a_moved_date_says_which_masses_no_longer_fit_and_what_their_title_shows() {
    let plans = parish_with_masses();
    let moved = review(&plans, |details| details.date = date("2027-01-03"));
    for mass in &moved.masses {
        assert_eq!(mass.misfit_before, None);
        assert_eq!(mass.misfit_after, Some(ScheduleError::OtherDay));
        assert_eq!(mass.title_cue, [SharedField::Date]);
    }
    let renamed = review(&plans, |details| details.title = "Another".to_owned());
    let affected: Vec<_> = renamed.affected().map(|mass| mass.plan).collect();
    assert_eq!(affected, [PLAIN, EVENING].map(plan_id));
}

#[test]
fn a_new_date_says_which_masses_become_past_or_are_no_longer_past() {
    let mut plans = parish_with_masses();
    let into = review(&plans, |details| details.date = date("2026-12-20"));
    assert_eq!(into.masses.len(), 3);
    for mass in &into.masses {
        assert_eq!((mass.past_before, mass.past_after), (false, true));
    }
    plans
        .edit_celebration(celebration_id(1), revision(40), into.details)
        .expect("edit");
    let back = review(&plans, |details| details.date = date(SUNDAY));
    for mass in &back.masses {
        assert_eq!((mass.past_before, mass.past_after), (true, false));
        assert!(mass.is_affected());
    }
}

#[test]
fn becoming_past_alone_affects_a_mass() {
    let mut plans = parish_with_masses();
    let plain = plan_id(PLAIN);
    let hidden = TitleCue {
        enabled: false,
        ..TitleCue::default()
    };
    plans
        .set_title_cue(plain, revision(41), hidden)
        .expect("title");
    // It fits neither date.
    let mut moved = now(&plans);
    moved.date = date("2027-01-03");
    plans
        .edit_celebration(celebration_id(1), revision(42), moved)
        .expect("edit");
    let review = review(&plans, |details| details.date = date("2026-12-20"));
    let mass = of(&review, PLAIN);
    assert_eq!(mass.misfit_before, Some(ScheduleError::OtherDay));
    assert_eq!(mass.misfit_after, mass.misfit_before);
    assert!(mass.rules.is_empty() && mass.title_cue.is_empty());
    assert!(mass.is_affected());
}

#[test]
fn tags_changed_on_both_sides_are_all_kept() {
    let mut base = details(SUNDAY, "Holy Family", None);
    for tag in ["Kasal", "Fiesta"] {
        base.add_tag(tag).expect("tag");
    }
    let mut mine = base.clone();
    mine.tags = vec!["Fiesta".to_owned(), "Simbang Gabi".to_owned()];
    let mut theirs = base.clone();
    theirs.tags = vec![
        "Kasal".to_owned(),
        "simbang gabi".to_owned(),
        "Bag-o".to_owned(),
    ];
    let both = mine.rebased(&base, &theirs);
    assert_eq!(both.tags, ["simbang gabi", "Bag-o"]);
}

#[test]
fn a_color_and_tags_affect_no_mass() {
    let plans = parish_with_masses();
    let review = review(&plans, |details| {
        details.color = Some(LiturgicalColor::Violet);
        details.add_tag("Fiesta").expect("tag");
    });
    assert_eq!(review.fields, [SharedField::Color, SharedField::Tags]);
    assert_eq!(review.affected().count(), 0);
}

#[test]
fn a_change_that_cannot_be_saved_cannot_be_reviewed() {
    let mut plans = parish_with_masses();
    let id = celebration_id(1);
    let mut blank = now(&plans);
    blank.title = " ".to_owned();
    assert_eq!(
        plans.review_celebration(id, blank, date(TODAY)),
        Err(MassPlanError::BlankTitle)
    );
    let details = now(&plans);
    let made = review(&plans, |details| details.title = "Another".to_owned());
    plans
        .archive_celebration(id, Timestamp::from_millis(2))
        .expect("archive");
    let archived = MassPlanError::Archived(PlanRecord::Celebration(id));
    let refused = plans.review_celebration(id, details, date(TODAY));
    assert_eq!(refused, Err(archived));
    assert_eq!(plans.after_review(&made), None);
}

#[test]
fn a_review_differs_once_the_celebration_or_a_mass_has_changed() {
    let mut plans = parish_with_masses();
    let lent = |details: &mut CelebrationDetails| details.season = Some(Season::Lent);
    let made = review(&plans, lent);
    assert_eq!(review(&plans, lent), made);

    let entrance = ids(plans.plan(plan_id(PLAIN)).expect("plan"))[0];
    plans
        .set_override(plan_id(PLAIN), revision(30), entrance, Some(Override::Omit))
        .expect("omit");
    assert_ne!(review(&plans, lent), made);

    let mut other = now(&plans);
    other.color = Some(LiturgicalColor::Red);
    plans
        .edit_celebration(celebration_id(1), revision(31), other)
        .expect("edit");
    assert_eq!(plans.after_review(&made), None);
}

#[test]
fn a_change_made_over_another_keeps_the_fields_it_did_not_touch() {
    let base = details(SUNDAY, "Holy Family", Some(Season::Christmas));
    let mut mine = base.clone();
    mine.season = Some(Season::Lent);
    mine.add_tag("Fiesta").expect("tag");
    let mut theirs = base.clone();
    theirs.title = "The Holy Family".to_owned();
    theirs.season = Some(Season::Advent);
    let both = mine.rebased(&base, &theirs);
    assert_eq!(both.title, "The Holy Family");
    assert_eq!(both.season, Some(Season::Lent));
    assert_eq!(both.tags, ["Fiesta"]);
    assert_eq!(base.rebased(&base, &theirs), theirs);
}

#[test]
fn a_tag_is_added_once_whatever_its_case_and_never_blank() {
    let mut held = details(SUNDAY, "Holy Family", None);
    held.add_tag("  Simbang Gabi ").expect("tag");
    assert_eq!(held.add_tag("  "), Err(MassPlanError::BlankTag));
    let again = held.add_tag("simbang  gabi");
    assert_eq!(again, Err(MassPlanError::DuplicateTag));
    assert_eq!(held.tags, ["Simbang Gabi"]);
}

#[test]
fn a_customized_song_and_typed_words_are_as_they_were_after_the_change() {
    let mut plans = parish_with_masses();
    let review = review(&plans, |details| {
        details.season = Some(Season::Lent);
        details.day = Some(LiturgicalDay::Weekday);
    });
    plans
        .edit_celebration(celebration_id(1), revision(91), review.details)
        .expect("edit");
    let plan = plans.plan(plan_id(CHOSEN)).expect("plan");
    let held = items(plan);
    let ItemContent::Song(song) = held[0].content() else {
        panic!("a Song");
    };
    assert!(matches!(
        song.song,
        Some(ChosenSong::Library { copy: Some(_), .. })
    ));
    assert_eq!(held[0].inclusion().operator(), Some(Override::Include));
    assert_eq!(held[1].inclusion().operator(), Some(Override::Omit));
    let text = reading_of(held[2]).text.as_ref().expect("words");
    assert_eq!(text.for_operator(), "Sa pag-abot sa panahon");
    assert_eq!(plan.title_cue().title.as_deref(), Some("Our own title"));
}
