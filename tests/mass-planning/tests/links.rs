//! T3.15c acceptance tests for the links from a Mass plan to Library entries.

mod common;

use common::*;
use domain::identity::{ExchangeId, PresentationSlideId};
use domain::mass_planning::{
    CopiedItem, EntryFacts, EntryRevisions, Evaluation, HeaderChoice, HydratePlan, Inclusion,
    LinkState, LinkedEntry, LocalContent, MassPlanError, MassPlans, NotCopied, Outcome,
    PlanHydrationError, PlanItem, PlanItemState, PlanRecord, Reason, Season,
};
use domain::mass_sections::{MassSections, SectionError};
use domain::reusable_content::{
    Exchange, LiturgicalRole, PresentationContent, PresentationSlide, Response, ResponseContent,
    ResponseFinding, ResponseSpeaker, ReusableContentError, SlideContent,
};

/// The items of the plan these tests use: two of one response entry, one
/// General Presentation and a Hold-free rest.
const KYRIE_ONE: usize = 0;
const KYRIE_TWO: usize = 1;
const NOTICE: usize = 2;
const SONG: usize = 3;

fn words(text: &str) -> LocalContent {
    LocalContent::Response(response_words(text))
}

fn response_words(text: &str) -> ResponseContent {
    ResponseContent {
        role: LiturgicalRole::PenitentialAct,
        language: "Cebuano".into(),
        header: HeaderChoice::Inherit,
        exchanges: vec![Exchange {
            id: ExchangeId::from_entity(entity(80)),
            prompt: None,
            response: Response {
                speaker: ResponseSpeaker::All,
                text: text.into(),
            },
        }],
    }
}

fn notice(body: &str) -> LocalContent {
    LocalContent::Presentation(PresentationContent {
        slides: vec![PresentationSlide {
            id: PresentationSlideId::from_entity(entity(81)),
            auto_play_seconds: None,
            content: SlideContent::Text {
                header: None,
                body: body.into(),
                footer: None,
            },
        }],
        ..PresentationContent::default()
    })
}

fn linked_template() -> domain::mass_planning::MassTemplate {
    template(
        700,
        "Cebuano",
        vec![
            response(710, "Kyrie", 900),
            response(711, "Kyrie again", 900),
            presentation(712, "Notices", 950),
            song_slot(
                713,
                "Entrance",
                domain::mass_planning::Requirement::Required,
            ),
        ],
    )
}

fn linked() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &linked_template());
    plans
}

fn bindings(plans: &MassPlans, plan: u16) -> EntryRevisions {
    plans.plan(plan_id(plan)).expect("plan").bindings().clone()
}

fn bound(list: &[(LinkedEntry, u16)]) -> EntryRevisions {
    list.iter()
        .map(|(entry, n)| (*entry, revision(*n)))
        .collect()
}

fn item(plans: &MassPlans, position: usize) -> domain::identity::MassItemId {
    ids(plans.plan(plan_id(2)).expect("plan"))[position]
}

fn local(plans: &MassPlans, plan: u16, position: usize) -> Option<(u16, LocalContent)> {
    let item = items(plans.plan(plan_id(plan)).expect("plan"))[position];
    item.local().map(|copy| {
        let base = (9000..9600)
            .find(|n| revision(*n) == copy.base)
            .expect("base");
        (base, copy.content.clone())
    })
}

/// Changes one item of plan 2 for this Mass, starting from what it shows.
fn customize(plans: &mut MassPlans, n: u16, position: usize, shown: u16, content: LocalContent) {
    let item = item(plans, position);
    plans
        .customize(plan_id(2), revision(n), item, revision(shown), content)
        .expect("customize");
}

#[test]
fn a_plan_from_a_template_binds_each_entry_once_to_its_latest_revision() {
    let plans = linked();
    assert_eq!(
        bindings(&plans, 2),
        bound(&[(response_entry(900), 9000), (presentation_entry(950), 9500)])
    );
    let item = items(plans.plan(plan_id(2)).expect("plan"));
    assert_eq!(item[KYRIE_ONE].linked_entry(), Some(response_entry(900)));
    assert_eq!(item[NOTICE].linked_entry(), Some(presentation_entry(950)));
    assert_eq!(item[SONG].linked_entry(), None);
}

#[test]
fn a_linked_entry_the_caller_does_not_know_is_refused_by_name() {
    let mut plans = plans_with_a_sunday();
    let before = plans.clone();
    let known = bound(&[(response_entry(900), 9000)]);
    assert_eq!(
        plans
            .create_from_template(
                celebration_id(1),
                new_plan(2, sunday_morning()),
                &linked_template(),
                &parish(),
                &known,
                source(2000),
            )
            .map(|_| ()),
        Err(MassPlanError::UnknownEntry {
            entry: presentation_entry(950),
            item: "Notices".into(),
        })
    );
    assert_eq!(plans, before);
}

#[test]
fn two_items_of_one_entry_are_updated_in_one_step() {
    let mut plans = linked();
    let entry = response_entry(900);
    plans
        .update_link(plan_id(2), revision(3), entry, revision(9001))
        .expect("update");
    let plan = plans.plan(plan_id(2)).expect("plan");
    assert_eq!(plan.revision(), revision(3));
    assert_eq!(plan.bindings()[&entry], revision(9001));
    let state = |position| {
        plan.link_state(ids(plan)[position], |_| {
            Some(EntryFacts {
                latest: revision(9001),
                archived: false,
            })
        })
    };
    for position in [KYRIE_ONE, KYRIE_TWO] {
        assert_eq!(state(position), Ok(LinkState::default()));
    }

    let before = plans.clone();
    assert_eq!(
        plans.update_link(plan_id(2), revision(4), entry, revision(9001)),
        Err(MassPlanError::LinkUpToDate(entry))
    );
    assert_eq!(
        plans.update_link(plan_id(2), revision(4), response_entry(901), revision(9011)),
        Err(MassPlanError::NotBound(response_entry(901)))
    );
    assert_eq!(plans, before);
}

#[test]
fn the_binding_goes_with_the_last_linked_item_and_returns_at_the_latest() {
    let mut plans = linked();
    let first = item(&plans, KYRIE_ONE);
    let second = item(&plans, KYRIE_TWO);
    plans
        .edit_sections(plan_id(2), revision(3), &latest(), |sections| {
            sections.remove_item(first).map(|_| ())
        })
        .expect("remove one");
    assert!(bindings(&plans, 2).contains_key(&response_entry(900)));
    let section = plans.plan(plan_id(2)).expect("plan").sections().sections()[0].id();
    let removed = items(plans.plan(plan_id(2)).expect("plan"))[0].clone();
    plans
        .edit_sections(plan_id(2), revision(4), &latest(), |sections| {
            sections.remove_item(second).map(|_| ())
        })
        .expect("remove the last");
    assert_eq!(
        bindings(&plans, 2),
        bound(&[(presentation_entry(950), 9500)])
    );

    let mut newer = latest();
    newer.insert(response_entry(900), revision(9001));
    newer.insert(presentation_entry(950), revision(9501));
    let before = plans.clone();
    assert!(matches!(
        plans.edit_sections(
            plan_id(2),
            revision(5),
            &EntryRevisions::new(),
            |sections| { sections.add_item(section, 0, removed.clone()) }
        ),
        Err(MassPlanError::UnknownEntry { .. })
    ));
    assert_eq!(plans, before);
    plans
        .edit_sections(plan_id(2), revision(5), &newer, |sections| {
            sections.add_item(section, 0, removed.clone())
        })
        .expect("link again");
    assert_eq!(bindings(&plans, 2)[&response_entry(900)], revision(9001));
    // A bound entry keeps its revision when it is linked once more.
    assert_eq!(
        bindings(&plans, 2)[&presentation_entry(950)],
        revision(9500)
    );
}

#[test]
fn a_changed_item_keeps_its_own_copy_and_stops_following_the_binding() {
    let mut plans = linked();
    customize(&mut plans, 3, KYRIE_ONE, 9000, words("Ginoo, kaloy-i kami"));
    assert_eq!(
        local(&plans, 2, KYRIE_ONE),
        Some((9000, words("Ginoo, kaloy-i kami")))
    );
    assert_eq!(local(&plans, 2, KYRIE_TWO), None);
    let first = items(plans.plan(plan_id(2)).expect("plan"))[KYRIE_ONE];
    assert_eq!(first.linked_entry(), Some(response_entry(900)));
    assert!(bindings(&plans, 2).contains_key(&response_entry(900)));

    customize(&mut plans, 4, KYRIE_TWO, 9000, words("Kristo"));
    assert_eq!(
        bindings(&plans, 2),
        bound(&[(presentation_entry(950), 9500)])
    );

    let item = item(&plans, KYRIE_ONE);
    plans
        .edit_local(plan_id(2), revision(5), item, words("Ginoo"))
        .expect("edit");
    assert_eq!(local(&plans, 2, KYRIE_ONE), Some((9000, words("Ginoo"))));
}

#[test]
fn a_change_for_one_mass_follows_the_entrys_own_rules() {
    let mut plans = linked();
    let before = plans.clone();
    let kyrie = item(&plans, KYRIE_ONE);
    let song = item(&plans, SONG);
    let attempt = |plans: &mut MassPlans, item, shown, content| {
        plans.customize(plan_id(2), revision(3), item, revision(shown), content)
    };
    assert_eq!(
        attempt(&mut plans, song, 9000, words("x")),
        Err(MassPlanError::NoLibraryEntry(song))
    );
    assert_eq!(
        attempt(&mut plans, kyrie, 9500, notice("x")),
        Err(MassPlanError::StaleContent(kyrie))
    );
    assert_eq!(
        attempt(&mut plans, kyrie, 9000, notice("x")),
        Err(MassPlanError::ContentNotAllowed(kyrie))
    );
    let mut blank = response_words("x");
    blank.header = HeaderChoice::Own("  ".into());
    assert_eq!(
        attempt(&mut plans, kyrie, 9000, LocalContent::Response(blank)),
        Err(MassPlanError::Content(ReusableContentError::BlankHeader))
    );
    assert_eq!(
        plans.edit_local(plan_id(2), revision(3), kyrie, words("x")),
        Err(MassPlanError::NotChanged(kyrie))
    );
    assert_eq!(
        plans.return_to_library(plan_id(2), revision(3), kyrie, &latest()),
        Err(MassPlanError::NotChanged(kyrie))
    );
    assert_eq!(plans, before);

    customize(&mut plans, 3, KYRIE_ONE, 9000, words(""));
    assert_eq!(
        plans.customize(plan_id(2), revision(4), kyrie, revision(9000), words("y")),
        Err(MassPlanError::ChangedForThisMass(kyrie))
    );
    assert_eq!(
        plans.promote(plan_id(2), revision(4), kyrie, notice("x"), revision(9001)),
        Err(MassPlanError::ContentNotAllowed(kyrie))
    );
    let copy = local(&plans, 2, KYRIE_ONE).expect("copy").1;
    let LocalContent::Response(copy) = copy else {
        panic!("a response");
    };
    assert_eq!(
        copy.findings(),
        [ResponseFinding::BlankResponse(ExchangeId::from_entity(
            entity(80)
        ))]
    );
}

#[test]
fn returning_to_the_library_follows_the_binding_or_takes_the_latest() {
    let mut plans = linked();
    let first = item(&plans, KYRIE_ONE);
    let mut newer = latest();
    newer.insert(response_entry(900), revision(9001));

    customize(&mut plans, 3, KYRIE_ONE, 9000, words("x"));
    plans
        .return_to_library(plan_id(2), revision(4), first, &newer)
        .expect("return");
    assert_eq!(local(&plans, 2, KYRIE_ONE), None);
    assert_eq!(bindings(&plans, 2)[&response_entry(900)], revision(9000));

    let second = item(&plans, KYRIE_TWO);
    customize(&mut plans, 5, KYRIE_ONE, 9000, words("x"));
    customize(&mut plans, 6, KYRIE_TWO, 9000, words("y"));
    plans
        .return_to_library(plan_id(2), revision(7), second, &newer)
        .expect("return");
    assert_eq!(bindings(&plans, 2)[&response_entry(900)], revision(9001));
}

#[test]
fn an_items_state_says_what_changed_since_the_revision_it_uses() {
    let mut plans = linked();
    let kyrie = item(&plans, KYRIE_ONE);
    let song = item(&plans, SONG);
    let state = |plans: &MassPlans, latest: u16, archived| {
        plans
            .plan(plan_id(2))
            .expect("plan")
            .link_state(kyrie, |entry| {
                (entry == response_entry(900)).then_some(EntryFacts {
                    latest: revision(latest),
                    archived,
                })
            })
    };
    let expected = |changed, moved_on, archived| {
        Ok(LinkState {
            changed,
            moved_on,
            archived,
        })
    };
    assert_eq!(state(&plans, 9000, false), expected(false, false, false));
    assert_eq!(state(&plans, 9001, true), expected(false, true, true));
    customize(&mut plans, 3, KYRIE_ONE, 9000, words("x"));
    assert_eq!(state(&plans, 9000, true), expected(true, false, true));
    assert_eq!(state(&plans, 9001, false), expected(true, true, false));

    let plan = plans.plan(plan_id(2)).expect("plan");
    assert_eq!(
        plan.link_state(song, |_| None),
        Err(MassPlanError::NoLibraryEntry(song))
    );
    assert!(matches!(
        plan.link_state(kyrie, |_| None),
        Err(MassPlanError::UnknownEntry { .. })
    ));
}

#[test]
fn an_items_header_choice_comes_before_the_contents_and_the_plans() {
    let mut plans = linked();
    let kyrie = item(&plans, KYRIE_ONE);
    let header = |plans: &MassPlans, content: &HeaderChoice| {
        plans
            .plan(plan_id(2))
            .expect("plan")
            .header_for(kyrie, Some((revision(9000), content)))
            .expect("header")
            .map(str::to_owned)
    };
    let own = HeaderChoice::Own("Entry".into());
    assert_eq!(
        header(&plans, &HeaderChoice::Inherit).as_deref(),
        Some("Cebuano response")
    );
    assert_eq!(header(&plans, &own).as_deref(), Some("Entry"));
    assert_eq!(header(&plans, &HeaderChoice::Hide), None);

    // A changed item shows the setting of its own copy.
    let mut content = response_words("x");
    content.header = HeaderChoice::Hide;
    customize(
        &mut plans,
        3,
        KYRIE_ONE,
        9000,
        LocalContent::Response(content),
    );
    assert_eq!(header(&plans, &own), None);
    plans
        .set_header_choice(
            plan_id(2),
            revision(4),
            kyrie,
            HeaderChoice::Own("Item".into()),
        )
        .expect("item header");
    assert_eq!(header(&plans, &own).as_deref(), Some("Item"));
}

#[test]
fn a_followed_entrys_header_must_come_from_the_bound_revision() {
    let mut plans = linked();
    let kyrie = item(&plans, KYRIE_ONE);
    let notices = item(&plans, NOTICE);
    let own = HeaderChoice::Own("Entry".into());
    let plan = plans.plan(plan_id(2)).expect("plan");
    for shown in [None, Some((revision(9001), &own))] {
        assert_eq!(
            plan.header_for(kyrie, shown),
            Err(MassPlanError::StaleContent(kyrie))
        );
    }
    assert_eq!(
        plan.header_for(notices, None),
        Err(MassPlanError::StaleContent(notices))
    );
    assert_eq!(
        plan.header_for(item_id(1), None),
        Err(MassPlanError::UnknownItem(item_id(1)))
    );

    // A changed item shows its own copy and needs no revision.
    let mut content = response_words("x");
    content.header = HeaderChoice::Own("Copy".into());
    customize(
        &mut plans,
        3,
        KYRIE_ONE,
        9000,
        LocalContent::Response(content),
    );
    let plan = plans.plan(plan_id(2)).expect("plan");
    assert_eq!(plan.header_for(kyrie, None), Ok(Some("Copy")));
}

#[test]
fn a_psalm_and_a_general_presentation_take_no_header_from_content() {
    let mut plans = linked();
    let own = HeaderChoice::Own("Entry".into());
    let notices = item(&plans, NOTICE);
    let plan = plans.plan(plan_id(2)).expect("plan");
    assert_eq!(
        plan.header_for(notices, Some((revision(9500), &own))),
        Ok(None)
    );

    from_template(&mut plans, 3, &cebuano());
    let plan = plans.plan(plan_id(3)).expect("plan");
    assert_eq!(
        plan.header_for(ids(plan)[PSALM], Some((revision(9000), &own))),
        Ok(Some("Cebuano psalm"))
    );
}

#[test]
fn renaming_moving_and_linking_again_keep_the_binding() {
    let mut plans = linked();
    let mut newer = latest();
    newer.insert(response_entry(900), revision(9001));
    let section = plans.plan(plan_id(2)).expect("plan").sections().sections()[0].id();
    let first = item(&plans, KYRIE_ONE);
    let another = PlanItem::restore(
        CopiedItem::new(
            response(720, "Kyrie once more", 900),
            Inclusion::new(Evaluation {
                outcome: Outcome::Included,
                reason: Reason::Unconditional,
            }),
        ),
        PlanItemState::default(),
    )
    .expect("item");
    let mut edit = |n, change: &dyn Fn(&mut MassSections<PlanItem>) -> Result<(), SectionError>| {
        plans
            .edit_sections(plan_id(2), revision(n), &newer, change)
            .expect("edit");
        assert_eq!(bindings(&plans, 2)[&response_entry(900)], revision(9000));
    };
    edit(3, &|sections| sections.rename_section(section, "Opening"));
    edit(4, &|sections| sections.move_item(first, section, 2));
    edit(5, &|sections| {
        sections.add_item(section, 0, another.clone())
    });
}

#[test]
fn updating_leaves_a_changed_item_as_it_is_and_says_it_is_behind() {
    let mut plans = linked();
    customize(&mut plans, 3, KYRIE_ONE, 9000, words("mine"));
    plans
        .update_link(plan_id(2), revision(4), response_entry(900), revision(9001))
        .expect("update");
    assert_eq!(local(&plans, 2, KYRIE_ONE), Some((9000, words("mine"))));
    let plan = plans.plan(plan_id(2)).expect("plan");
    let state = |position| {
        plan.link_state(ids(plan)[position], |_| {
            Some(EntryFacts {
                latest: revision(9001),
                archived: false,
            })
        })
    };
    let behind = LinkState {
        changed: true,
        moved_on: true,
        archived: false,
    };
    assert_eq!(state(KYRIE_ONE), Ok(behind));
    assert_eq!(state(KYRIE_TWO), Ok(LinkState::default()));
}

#[test]
fn promoting_links_the_item_again_when_it_shows_what_was_saved() {
    let mut plans = linked();
    let first = item(&plans, KYRIE_ONE);
    customize(&mut plans, 3, KYRIE_ONE, 9000, words("new"));
    plans
        .promote(plan_id(2), revision(4), first, words("new"), revision(9001))
        .expect("promote");
    assert_eq!(local(&plans, 2, KYRIE_ONE), None);
    // The other linked item shows the saved revision too.
    assert_eq!(bindings(&plans, 2)[&response_entry(900)], revision(9001));
}

#[test]
fn promoting_other_content_keeps_the_copy_on_the_new_revision() {
    let mut plans = linked();
    let first = item(&plans, KYRIE_ONE);
    customize(&mut plans, 3, KYRIE_ONE, 9000, words("mine"));
    customize(&mut plans, 4, KYRIE_TWO, 9000, words("other"));
    plans
        .promote(
            plan_id(2),
            revision(5),
            first,
            words("reviewed"),
            revision(9001),
        )
        .expect("promote");
    assert_eq!(local(&plans, 2, KYRIE_ONE), Some((9001, words("mine"))));
    // Nothing follows the entry, so nothing is bound.
    assert!(!bindings(&plans, 2).contains_key(&response_entry(900)));

    let linked = item(&plans, NOTICE);
    let before = plans.clone();
    assert_eq!(
        plans.promote(plan_id(2), revision(6), linked, notice("x"), revision(9501)),
        Err(MassPlanError::NotChanged(linked))
    );
    assert_eq!(plans, before);
}

#[test]
fn reuse_and_a_same_language_duplicate_copy_links_and_changes_as_they_are() {
    let mut plans = linked();
    customize(&mut plans, 3, KYRIE_ONE, 9000, words("this Mass"));
    plans
        .create_celebration(
            celebration_id(5),
            revision(5),
            details("2027-01-03", "Later", Some(Season::Christmas)),
        )
        .expect("celebration");
    plans
        .duplicate(plan_id(2), new_plan(3, sunday_morning()), source(3000))
        .expect("duplicate");
    plans
        .reuse(
            plan_id(2),
            celebration_id(5),
            new_plan(4, schedule("2027-01-03", "09:00", false)),
            source(4000),
        )
        .expect("reuse");
    for copy in [3, 4] {
        assert_eq!(bindings(&plans, copy), bindings(&plans, 2));
        assert_eq!(
            local(&plans, copy, KYRIE_ONE),
            Some((9000, words("this Mass")))
        );
        assert_eq!(local(&plans, copy, KYRIE_TWO), None);
    }
}

#[test]
fn a_duplicate_into_another_language_binds_the_target_templates_entries() {
    let mut plans = linked();
    customize(&mut plans, 3, NOTICE, 9500, notice("Sa Sabado"));
    customize(&mut plans, 4, KYRIE_ONE, 9000, words("this Mass"));
    let english = template(
        800,
        "English",
        vec![
            response(810, "Kyrie", 901),
            presentation(812, "Notices", 950),
        ],
    );
    let mut newer = latest();
    newer.insert(presentation_entry(950), revision(9501));
    let derivation = plans
        .derive(plan_id(2), &english, |_, _| false, &newer, source(3000))
        .expect("derive");
    // The other response item holds no change, so it is not listed.
    for position in [KYRIE_ONE, NOTICE] {
        let changed = NotCopied::Overrides(item(&plans, position));
        assert!(derivation.summary().not_copied.contains(&changed));
    }
    let second = item(&plans, KYRIE_TWO);
    assert!(
        !derivation
            .summary()
            .not_copied
            .contains(&NotCopied::Overrides(second))
    );
    plans
        .create_derived(&derivation, new_plan(3, sunday_morning()))
        .expect("create");
    assert_eq!(
        bindings(&plans, 3),
        bound(&[(response_entry(901), 9010), (presentation_entry(950), 9501)])
    );
    assert!(
        items(plans.plan(plan_id(3)).expect("plan"))
            .iter()
            .all(|item| item.local().is_none())
    );
}

#[test]
fn a_stored_plan_needs_exactly_the_bindings_its_items_use() {
    let plans = linked();
    let stored = || {
        (
            plans
                .celebrations()
                .map(domain::mass_planning::HydrateCelebration::from)
                .collect::<Vec<_>>(),
            HydratePlan::from(plans.plan(plan_id(2)).expect("plan")),
        )
    };
    let (celebrations, plan) = stored();
    assert_eq!(
        MassPlans::hydrate(celebrations, vec![plan], vec![]),
        Ok(plans.clone())
    );
    let refused = |change: fn(&mut HydratePlan)| {
        let (celebrations, mut plan) = stored();
        change(&mut plan);
        MassPlans::hydrate(celebrations, vec![plan], vec![]).map(|_| ())
    };
    let breach = |cause| {
        Err(PlanHydrationError {
            record: PlanRecord::Plan(plan_id(2)),
            cause,
        })
    };
    assert_eq!(
        refused(|plan| {
            plan.bindings.remove(&response_entry(900));
        }),
        breach(MassPlanError::MissingBinding(response_entry(900)))
    );
    assert_eq!(
        refused(|plan| {
            plan.bindings.insert(response_entry(901), revision(9010));
        }),
        breach(MassPlanError::UnusedBinding(response_entry(901)))
    );
}
