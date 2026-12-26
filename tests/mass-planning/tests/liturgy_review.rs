//! T3.14b acceptance tests: a Liturgy import beside the Masses of a
//! Celebration, and copying it into them.

mod common;

use common::*;
use domain::civil::CivilDate;
use domain::identity::{EntityId, ExchangeId, MassItemId, PsalmVerseId, Timestamp};
use domain::mass_planning::liturgy_import::{
    Answer, CelebrationMatch, Decision, DroppedChoice, EntryLanguage, EntryPlace, EntryReview,
    ImportReading, ImportResponse, LiturgyApplyError, LiturgyCelebration, LiturgyChoices,
    LiturgyDocument, LiturgyReview, Named, Outcome, Part, PlanReview, Question, Reason,
    ResponsePlace, ReusedWords, Slot, Target, validate_liturgy,
};
use domain::mass_planning::{
    ItemContent, MassPlan, MassPlans, MassTemplate, PlanItem, PsalmContent, PsalmVerse,
    ReadingContent, ReadingExchanges, ReadingRole, Requirement, TemplateItem, TemplateItemKind,
};
use domain::private_text::PrivateText;
use domain::reusable_content::{Exchange, Prompt, PromptSpeaker, Response, ResponseSpeaker};
use domain::song_library::Language;

use EntryPlace::{Reading as R, Response as S};

fn id(n: usize) -> EntityId {
    EntityId::parse(&format!("00000000-0000-4000-8000-{n:012}")).expect("id")
}

fn cebuano_language() -> Language {
    match EntryLanguage::named("Cebuano".to_owned()) {
        EntryLanguage::Listed(language) => language,
        other => panic!("{other:?}"),
    }
}

fn reading(n: usize, role: &str, text: &str) -> ImportReading {
    ImportReading {
        id: id(n),
        role: Named::<ReadingRole>::from_name(role.to_owned()),
        language: Some(EntryLanguage::named("Cebuano".to_owned())),
        citation: Some(format!("{role} 1:{n}")),
        title: None,
        text: text.into(),
    }
}

fn response(n: usize, role: &str, follows: Option<usize>, text: &str) -> ImportResponse {
    ImportResponse {
        id: id(n),
        role: Named::<ResponsePlace>::from_name(role.to_owned()),
        language: Some(EntryLanguage::named("Cebuano".to_owned())),
        follows: follows.map(id),
        prompt_speaker: None,
        prompt: None,
        speaker: None,
        text: text.to_owned(),
    }
}

fn document(readings: Vec<ImportReading>, responses: Vec<ImportResponse>) -> LiturgyDocument {
    let document = LiturgyDocument {
        id: id(1),
        source: Some("Sulugoon".to_owned()),
        celebration: LiturgyCelebration {
            id: id(2),
            date: date(SUNDAY),
            title: "Holy Family".to_owned(),
        },
        readings,
        responses,
    };
    assert_eq!(validate_liturgy(&document), []);
    document
}

/// A First Reading, a Psalm with its refrain, and a Gospel with an acclamation
/// and one exchange on each side.
fn usual() -> LiturgyDocument {
    let mut opening = response(23, "opening", Some(12), "Ug uban kanimo.");
    opening.prompt = Some("Ang Ginoo uban kaninyo.".into());
    opening.prompt_speaker = Some(Named::Known(PromptSpeaker::Deacon));
    let mut gospel = reading(12, "gospel", "Niadtong panahona.");
    gospel.title = Some("Ang Maayong Balita".to_owned());
    document(
        vec![
            reading(10, "first-reading", "Pagbasa."),
            reading(11, "responsorial-psalm", "Una nga bersikulo.\n\nIkaduha."),
            gospel,
        ],
        vec![
            response(21, "psalm-refrain", Some(11), "Bulahan sila."),
            response(22, "acclamation", Some(12), "Aleluya."),
            opening,
            response(24, "closing", Some(12), "Pagdayeg kanimo."),
        ],
    )
}

fn today() -> CivilDate {
    date(SATURDAY)
}

fn review_with(
    document: &LiturgyDocument,
    plans: &MassPlans,
    choices: LiturgyChoices,
) -> LiturgyReview {
    LiturgyReview::new(document, plans, today(), choices)
}

fn review(document: &LiturgyDocument, plans: &MassPlans) -> LiturgyReview {
    review_with(document, plans, LiturgyChoices::default())
}

/// One Cebuano plan, number 2, of the Sunday.
fn one_plan() -> MassPlans {
    with_template(&cebuano())
}

fn with_template(template: &MassTemplate) -> MassPlans {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, template);
    plans
}

fn slot(n: u16, role: ReadingRole) -> TemplateItem {
    reading_slot(n, &format!("Slot {n}"), role)
}

fn plan(plans: &MassPlans, n: u16) -> &MassPlan {
    plans.plan(plan_id(n)).expect("plan")
}

fn of(review: &LiturgyReview, n: u16) -> &PlanReview {
    let mut found = review.plans().iter();
    found.find(|it| it.plan == plan_id(n)).expect("offered")
}

fn entry(review: &LiturgyReview, n: u16, place: EntryPlace) -> &EntryReview {
    let mut entries = of(review, n).entries.iter();
    entries.find(|it| it.entry == place).expect("entry")
}

fn outcomes(review: &LiturgyReview, n: u16) -> Vec<Outcome> {
    of(review, n).entries.iter().map(|it| it.outcome).collect()
}

/// The decision that is open for an entry.
fn open(review: &LiturgyReview, n: u16, place: EntryPlace) -> &Decision {
    let found = entry(review, n, place);
    assert_eq!(found.outcome, Outcome::NeedsDecision, "{found:?}");
    let mut decisions = found.decisions.iter();
    decisions.find(|it| it.answer.is_none()).expect("open")
}

/// Asserts why an entry is asked in plan 2, and gives the possible answers.
fn asked(review: &LiturgyReview, place: EntryPlace, reasons: &[Reason]) -> Vec<Answer> {
    let decision = open(review, 2, place);
    assert_eq!(decision.reasons, reasons);
    of(review, 2).answers(decision)
}

/// The review again after answering the open decision of an entry in plan 2.
fn answer(
    review: &LiturgyReview,
    document: &LiturgyDocument,
    plans: &MassPlans,
    place: EntryPlace,
    answer: Answer,
) -> LiturgyReview {
    let mut choices = review.choices().clone();
    choices.answer(plan_id(2), place, open(review, 2, place), answer);
    let next = review_with(document, plans, choices);
    assert_eq!(next.dropped(), []);
    next
}

/// The plans after copying, and how many got a new revision.
fn copied(
    review: &LiturgyReview,
    document: &LiturgyDocument,
    plans: &MassPlans,
) -> (MassPlans, usize) {
    use domain::mass_planning::{HydrateCelebration, HydratePlan};
    let changed = review
        .apply(document, plans, source(40_000))
        .expect("applied");
    let current = plans.plans().map(|old| {
        let new = changed.iter().find(|new| new.id() == old.id());
        HydratePlan::from(new.unwrap_or(old))
    });
    let celebrations = plans.celebrations().map(HydrateCelebration::from);
    let after = MassPlans::hydrate(celebrations.collect(), current.collect(), Vec::new());
    (after.expect("stored"), changed.len())
}

fn item(plans: &MassPlans, n: u16, position: usize) -> &PlanItem {
    items(plan(plans, n))[position]
}

fn psalm_of(item: &PlanItem) -> &PsalmContent {
    match item.content() {
        ItemContent::Psalm { psalm, .. } => psalm,
        other => panic!("not a Psalm: {other:?}"),
    }
}

fn verses(psalm: &PsalmContent) -> Vec<&str> {
    let verses = psalm.verses.iter();
    verses.map(|verse| verse.text.for_operator()).collect()
}

fn exchange(n: u16, prompt: Option<&str>, text: &str) -> Exchange {
    Exchange {
        id: ExchangeId::from_entity(entity(n)),
        prompt: prompt.map(|text| Prompt {
            speaker: PromptSpeaker::Priest,
            text: text.into(),
        }),
        response: Response {
            speaker: ResponseSpeaker::All,
            text: text.to_owned(),
        },
    }
}

fn said(exchanges: &[Exchange]) -> Vec<&str> {
    let said = exchanges.iter();
    said.map(|it| it.response.text.as_str()).collect()
}

fn write_reading(plans: &mut MassPlans, n: u16, position: usize, next: u16, it: ReadingContent) {
    let item = item(plans, n, position).id();
    plans
        .set_reading(plan_id(n), revision(next), item, it)
        .expect("written");
}

fn write_psalm(plans: &mut MassPlans, n: u16, position: usize, next: u16, it: PsalmContent) {
    let item = item(plans, n, position).id();
    plans
        .set_psalm(plan_id(n), revision(next), item, it)
        .expect("written");
}

fn old_psalm() -> PsalmContent {
    PsalmContent {
        reference: Some("Old psalm".to_owned()),
        refrain: Some("Old refrain".to_owned()),
        verses: vec![PsalmVerse {
            id: PsalmVerseId::from_entity(entity(77)),
            text: "Old verse".into(),
        }],
        projected: true,
    }
}

fn old_gospel() -> ReadingContent {
    ReadingContent {
        title: Some("Old title".to_owned()),
        acclamation: Some(Response {
            speaker: ResponseSpeaker::Choir,
            text: "Old acclamation".to_owned(),
        }),
        projected: true,
        ..passage(Some("Old reference"), Some("Old passage"))
    }
}

/// Plan 2 of the Sunday, reused from a plan where every reading was filled and
/// `change` was made.
fn reused_after(change: impl FnOnce(&mut MassPlans)) -> MassPlans {
    let mut plans = MassPlans::new();
    for (n, day) in [(1, "2025-12-28"), (3, SUNDAY)] {
        plans
            .create_celebration(celebration_id(n), revision(n), details(day, "Family", None))
            .expect("celebration");
    }
    plans
        .create_from_template(
            celebration_id(1),
            new_plan(9, schedule("2025-12-28", "09:00", false)),
            &cebuano(),
            &parish(),
            &latest(),
            source(9000),
        )
        .expect("old plan");
    write_reading(&mut plans, 9, FIRST_READING, 91, old_gospel());
    write_psalm(&mut plans, 9, PSALM, 92, old_psalm());
    write_reading(&mut plans, 9, GOSPEL, 93, old_gospel());
    change(&mut plans);
    let new = new_plan(2, sunday_morning());
    plans
        .reuse(plan_id(9), celebration_id(3), new, source(2000))
        .expect("reused");
    plans
}

fn reused() -> MassPlans {
    reused_after(|_| {})
}

// The Celebration, the language and the plans.

#[test]
fn the_only_celebration_on_the_files_date_is_proposed() {
    let review = review(&usual(), &one_plan());
    let proposed = CelebrationMatch::Proposed(celebration_id(1));
    assert_eq!(*review.celebration(), proposed);
}

#[test]
fn no_or_several_celebrations_on_the_date_are_a_choice_to_make() {
    let mut other_day = usual();
    other_day.celebration.date = date("2026-12-25");
    let none = review(&other_day, &one_plan());
    assert_eq!(*none.celebration(), CelebrationMatch::Ask(vec![]));
    assert!(!none.is_settled());

    let mut plans = one_plan();
    let second = details(SUNDAY, "Another", None);
    plans
        .create_celebration(celebration_id(7), revision(7), second)
        .expect("celebration");
    let several = review(&usual(), &plans);
    let both = vec![celebration_id(1), celebration_id(7)];
    assert_eq!(*several.celebration(), CelebrationMatch::Ask(both));
    assert_eq!(several.plans(), []);
}

#[test]
fn another_date_is_allowed_with_a_warning() {
    let mut other_day = usual();
    other_day.celebration.date = date("2026-12-25");
    let mut choices = LiturgyChoices::default();
    choices.choose_celebration(Some(celebration_id(1)));
    let review = review_with(&other_day, &one_plan(), choices);
    let chosen = CelebrationMatch::Chosen {
        id: celebration_id(1),
        other_date: true,
    };
    assert_eq!(*review.celebration(), chosen);
    assert!(review.is_settled());
}

#[test]
fn an_archived_celebration_is_not_proposed_and_drops_the_choice_of_it() {
    let mut plans = one_plan();
    let at = Timestamp::parse("2026-12-01T00:00:00.000Z").expect("time");
    plans
        .archive_celebration(celebration_id(1), at)
        .expect("archived");
    let mut choices = LiturgyChoices::default();
    choices.choose_celebration(Some(celebration_id(1)));
    let review = review_with(&usual(), &plans, choices);
    assert_eq!(*review.celebration(), CelebrationMatch::Ask(vec![]));
    let dropped = [DroppedChoice::Celebration(celebration_id(1))];
    assert_eq!(review.dropped(), dropped);
}

#[test]
fn plans_in_the_language_are_offered_and_chosen_unless_past_or_archived() {
    let mut plans = one_plan();
    from_template(&mut plans, 3, &english());
    from_template(&mut plans, 4, &cebuano());
    let at = Timestamp::parse("2026-12-01T00:00:00.000Z").expect("time");
    plans.archive_plan(plan_id(4), at).expect("archived");
    let vigil = new_plan(5, schedule(SATURDAY, "18:00", true));
    plans
        .duplicate(plan_id(2), vigil, source(5000))
        .expect("vigil");

    let review = LiturgyReview::new(&usual(), &plans, date(SUNDAY), LiturgyChoices::default());
    let offered: Vec<_> = review
        .plans()
        .iter()
        .map(|it| (it.plan, it.past, it.chosen))
        .collect();
    assert_eq!(
        offered,
        [(plan_id(2), false, true), (plan_id(5), true, false)]
    );
    assert!(of(&review, 5).entries.is_empty());
}

#[test]
fn a_past_plan_may_be_chosen_and_another_left_out() {
    let plans = one_plan();
    let mut choices = LiturgyChoices::default();
    choices.choose_plan(plan_id(2), true);
    let after = date("2027-01-01");
    let past = LiturgyReview::new(&usual(), &plans, after, choices.clone());
    assert!(of(&past, 2).past && of(&past, 2).chosen);
    assert_eq!(copied(&past, &usual(), &plans).1, 1);

    choices.choose_plan(plan_id(2), false);
    let out = review_with(&usual(), &plans, choices);
    assert_eq!(copied(&out, &usual(), &plans).1, 0);
}

#[test]
fn entries_without_a_known_language_are_asked_about_once() {
    let mut document = usual();
    document.readings[0].language = None;
    document.responses[1].language = Some(EntryLanguage::named("Klingon".to_owned()));
    let plans = one_plan();
    let open = review(&document, &plans);
    let question = open.language().expect("asked");
    assert_eq!(question.entries, [R(0), S(1)]);
    assert!(!open.is_settled());
    assert_eq!(of(&open, 2).entries.len(), 5);

    let mut choices = open.choices().clone();
    choices.choose_language(Some(cebuano_language()));
    let settled = review_with(&document, &plans, choices);
    assert!(settled.is_settled());
    assert_eq!(outcomes(&settled, 2), [Outcome::New; 7]);
}

#[test]
fn a_language_answer_nobody_needs_is_dropped() {
    let cebuano = cebuano_language();
    let mut choices = LiturgyChoices::default();
    choices.choose_language(Some(cebuano));
    let review = review_with(&usual(), &one_plan(), choices);
    assert_eq!(review.language(), None);
    assert_eq!(review.dropped(), [DroppedChoice::Language(cebuano)]);
}

#[test]
fn a_file_in_two_languages_fills_the_plans_of_each() {
    let mut document = usual();
    let mut gospel = reading(30, "gospel", "At that time.");
    gospel.language = Some(EntryLanguage::named("en".to_owned()));
    document.readings.push(gospel);
    let mut plans = one_plan();
    from_template(&mut plans, 3, &english());
    let review = review(&document, &plans);
    assert_eq!(outcomes(&review, 2), [Outcome::New; 7]);
    assert_eq!(outcomes(&review, 3), [Outcome::New]);
    let (after, changed) = copied(&review, &document, &plans);
    assert_eq!(changed, 2);
    let text = |n| reading_of(item(&after, n, GOSPEL)).text.clone();
    assert_eq!(text(2), Some("Niadtong panahona.".into()));
    assert_eq!(text(3), Some("At that time.".into()));
}

// Copying.

#[test]
fn every_entry_goes_to_its_place_as_the_plans_own_text() {
    let plans = one_plan();
    let review = review(&usual(), &plans);
    assert!(review.is_settled());
    let place = entry(&review, 2, S(0)).place;
    let psalm = item(&plans, 2, PSALM).id();
    assert_eq!(
        place,
        Some(Slot {
            target: Target::Item(psalm),
            part: Part::Refrain,
        })
    );

    let (after, _) = copied(&review, &usual(), &plans);
    let first = reading_of(item(&after, 2, FIRST_READING));
    let expected = passage(Some("first-reading 1:10"), Some("Pagbasa."));
    assert_eq!(*first, expected);
    let psalm = psalm_of(item(&after, 2, PSALM));
    assert_eq!(verses(psalm), ["Una nga bersikulo.", "Ikaduha."]);
    assert_eq!(psalm.refrain.as_deref(), Some("Bulahan sila."));
    let gospel = reading_of(item(&after, 2, GOSPEL));
    assert_eq!(gospel.title.as_deref(), Some("Ang Maayong Balita"));
    let acclamation = gospel.acclamation.as_ref().expect("acclamation");
    assert_eq!(acclamation.text, "Aleluya.");
    let opening = &gospel.exchanges.opening[0];
    let prompt = opening.prompt.as_ref().expect("prompt");
    assert_eq!(prompt.speaker, PromptSpeaker::Deacon);
    assert_eq!(opening.response.speaker, ResponseSpeaker::All);
    assert_eq!(said(&gospel.exchanges.closing), ["Pagdayeg kanimo."]);
    let linked = |plans: &MassPlans| -> Vec<_> {
        let items = items(plan(plans, 2));
        items.iter().map(|item| item.linked_entry()).collect()
    };
    assert_eq!(linked(&after), linked(&plans));
}

#[test]
fn copying_the_same_file_again_finds_everything_unchanged() {
    let plans = one_plan();
    let first = review(&usual(), &plans);
    let (after, _) = copied(&first, &usual(), &plans);
    let again = review(&usual(), &after);
    assert_eq!(outcomes(&again, 2), [Outcome::Unchanged; 7]);
    assert_eq!(again.apply(&usual(), &after, source(1)), Ok(vec![]));
}

#[test]
fn what_the_file_does_not_name_stays_as_it_was() {
    let mut plans = one_plan();
    let shown = ReadingContent {
        projected: true,
        ..ReadingContent::default()
    };
    write_reading(&mut plans, 2, GOSPEL, 21, shown);
    let only_gospel = document(vec![reading(12, "gospel", "Niadtong panahona.")], vec![]);
    let (after, _) = copied(&review(&only_gospel, &plans), &only_gospel, &plans);
    assert!(reading_of(item(&after, 2, GOSPEL)).projected);
    for position in [ENTRANCE, GLORIA, KYRIE, FIRST_READING, PSALM] {
        assert_eq!(item(&after, 2, position), item(&plans, 2, position));
    }
    assert_ne!(plan(&after, 2).revision(), plan(&plans, 2).revision());
}

/// A plan whose Gospel has the template's exchanges on both sides.
fn with_exchanges() -> MassPlans {
    let kind = TemplateItemKind::ReadingSlot {
        role: ReadingRole::Gospel,
        exchanges: ReadingExchanges {
            opening: vec![exchange(71, None, "Template opening")],
            closing: vec![exchange(72, None, "Template closing")],
        },
    };
    let gospel = TemplateItem::new(item_id(511), "Gospel", Requirement::Required, kind);
    with_template(&template(500, "Cebuano", vec![gospel.expect("item")]))
}

#[test]
fn the_templates_exchanges_stay_unless_the_file_has_its_own() {
    let plans = with_exchanges();
    let gospel = reading(12, "gospel", "Niadtong panahona.");
    let without = document(vec![gospel.clone()], vec![]);
    let (after, _) = copied(&review(&without, &plans), &without, &plans);
    let exchanges = &reading_of(item(&after, 2, 0)).exchanges;
    assert_eq!(*exchanges, reading_of(item(&plans, 2, 0)).exchanges);

    let closing = response(24, "closing", Some(12), "Pagdayeg kanimo.");
    let with = document(vec![gospel], vec![closing]);
    let review = review(&with, &plans);
    assert_eq!(outcomes(&review, 2), [Outcome::New; 2]);
    let (after, _) = copied(&review, &with, &plans);
    let exchanges = &reading_of(item(&after, 2, 0)).exchanges;
    assert_eq!(said(&exchanges.opening), ["Template opening"]);
    assert_eq!(said(&exchanges.closing), ["Pagdayeg kanimo."]);
}

#[test]
fn several_closing_entries_are_exchanges_in_list_order() {
    let mut document = usual();
    let second = response(25, "closing", Some(12), "Amen.");
    document.responses.push(second);
    let plans = one_plan();
    let (after, _) = copied(&review(&document, &plans), &document, &plans);
    let exchanges = &reading_of(item(&after, 2, GOSPEL)).exchanges;
    assert_eq!(said(&exchanges.closing), ["Pagdayeg kanimo.", "Amen."]);
}

#[test]
fn a_review_is_copied_only_when_settled_and_onto_what_it_looked_at() {
    let mut plans = one_plan();
    let settled = review(&usual(), &plans);
    let mut other = usual();
    other.id = id(99);
    let refused = settled.apply(&other, &plans, source(1));
    assert_eq!(refused, Err(LiturgyApplyError::OtherDocument));

    write_reading(&mut plans, 2, GOSPEL, 21, old_gospel());
    let stale = settled.apply(&usual(), &plans, source(1));
    assert_eq!(stale, Err(LiturgyApplyError::StalePlan(plan_id(2))));
    let open = review(&usual(), &plans);
    let refused = open.apply(&usual(), &plans, source(1));
    assert_eq!(refused, Err(LiturgyApplyError::NotSettled));
}

// Words that Reuse marked.

#[test]
fn words_marked_by_reuse_are_replaced_without_asking_and_lose_the_mark() {
    let plans = reused();
    let review = review(&usual(), &plans);
    assert!(review.is_settled());
    assert_eq!(entry(&review, 2, R(1)).outcome, Outcome::ReplacesReused);
    let (after, _) = copied(&review, &usual(), &plans);
    for position in [FIRST_READING, PSALM, GOSPEL] {
        assert!(!item(&after, 2, position).needs_review());
    }
    let gospel = reading_of(item(&after, 2, GOSPEL));
    assert_eq!(gospel.text, Some("Niadtong panahona.".into()));
    assert!(gospel.projected);
    assert!(psalm_of(item(&after, 2, PSALM)).projected);
}

#[test]
fn a_reused_refrain_the_file_lacks_is_emptied_and_listed() {
    let plans = reused();
    let mut document = usual();
    document.responses.remove(0);
    let review = review(&document, &plans);
    let psalm = item(&plans, 2, PSALM).id();
    assert!(
        of(&review, 2)
            .emptied
            .contains(&(psalm, ReusedWords::Refrain))
    );
    let (after, _) = copied(&review, &document, &plans);
    let psalm = psalm_of(item(&after, 2, PSALM));
    assert_eq!(psalm.refrain, None);
    assert_eq!(verses(psalm), ["Una nga bersikulo.", "Ikaduha."]);
}

#[test]
fn a_reused_title_reference_and_acclamation_the_file_lacks_are_emptied_and_listed() {
    let plans = reused();
    let mut gospel = reading(12, "gospel", "Niadtong panahona.");
    gospel.citation = None;
    let document = document(vec![gospel], vec![]);
    let review = review(&document, &plans);
    let gospel = item(&plans, 2, GOSPEL).id();
    assert_eq!(
        of(&review, 2).emptied,
        [
            (gospel, ReusedWords::Title),
            (gospel, ReusedWords::Reference),
            (gospel, ReusedWords::Acclamation),
        ]
    );
    let (after, _) = copied(&review, &document, &plans);
    let gospel = reading_of(item(&after, 2, GOSPEL));
    let expected = ReadingContent {
        projected: true,
        ..passage(None, Some("Niadtong panahona."))
    };
    assert_eq!(*gospel, expected);
    let first = item(&after, 2, FIRST_READING);
    assert_eq!(first, item(&plans, 2, FIRST_READING), "not in the file");
}

#[test]
fn a_reused_psalm_reference_the_file_lacks_is_emptied() {
    let plans = reused();
    let mut document = usual();
    document.readings[1].citation = None;
    let (after, _) = copied(&review(&document, &plans), &document, &plans);
    assert_eq!(psalm_of(item(&after, 2, PSALM)).reference, None);
}

#[test]
fn own_exchanges_of_the_last_occasion_stay_with_a_warning() {
    let plans = reused_after(|plans| {
        let mut gospel = old_gospel();
        gospel.exchanges.closing = vec![exchange(73, None, "Old closing")];
        write_reading(plans, 9, GOSPEL, 94, gospel);
    });
    let mut document = usual();
    document.responses.pop();
    let review = review(&document, &plans);
    let gospel = item(&plans, 2, GOSPEL).id();
    assert_eq!(of(&review, 2).keeps_reused, [(gospel, Part::Closing)]);
    let (after, _) = copied(&review, &document, &plans);
    let exchanges = &reading_of(item(&after, 2, GOSPEL)).exchanges;
    assert_eq!(said(&exchanges.closing), ["Old closing"]);
}

#[test]
fn reused_words_that_are_the_files_already_stay_marked() {
    let plans = reused();
    let mut document = document(
        vec![reading(10, "first-reading", "Old passage")],
        Vec::new(),
    );
    document.readings[0].citation = Some("Old reference".to_owned());
    let review = review(&document, &plans);
    assert_eq!(outcomes(&review, 2), [Outcome::Unchanged]);
    assert_eq!(of(&review, 2).emptied, []);
    assert_eq!(copied(&review, &document, &plans).1, 0);
}

#[test]
fn a_reused_speaker_alone_is_replaced_and_the_mark_cleared() {
    let plans = reused_after(|plans| {
        let mut gospel = passage(Some("gospel 1:12"), Some("Niadtong panahona."));
        gospel.acclamation = Some(Response {
            speaker: ResponseSpeaker::Choir,
            text: "Aleluya.".to_owned(),
        });
        write_reading(plans, 9, GOSPEL, 94, gospel);
    });
    let document = document(
        vec![reading(12, "gospel", "Niadtong panahona.")],
        vec![response(22, "acclamation", Some(12), "Aleluya.")],
    );
    let review = review(&document, &plans);
    let expected = [Outcome::Unchanged, Outcome::ReplacesReused];
    assert_eq!(outcomes(&review, 2), expected);
    let (after, _) = copied(&review, &document, &plans);
    let gospel = item(&after, 2, GOSPEL);
    assert!(!gospel.needs_review());
    let acclamation = reading_of(gospel).acclamation.as_ref();
    assert_eq!(acclamation.expect("said").speaker, ResponseSpeaker::All);
}

// Words written by hand.

#[test]
fn words_written_by_hand_are_replaced_only_when_the_operator_says_so() {
    let mut plans = one_plan();
    write_reading(&mut plans, 2, GOSPEL, 21, old_gospel());
    let document = document(vec![reading(12, "gospel", "Niadtong panahona.")], vec![]);
    let open = review(&document, &plans);
    let answers = asked(&open, R(0), &[Reason::ChangedByHand]);
    assert_eq!(answers, [Answer::UseFile, Answer::Keep]);
    assert_eq!(open.open_decisions(), 1);

    let kept = answer(&open, &document, &plans, R(0), Answer::Keep);
    assert_eq!(outcomes(&kept, 2), [Outcome::Kept]);
    assert_eq!(copied(&kept, &document, &plans).1, 0);

    let used = answer(&open, &document, &plans, R(0), Answer::UseFile);
    assert_eq!(outcomes(&used, 2), [Outcome::ReplacesOwn]);
    assert_eq!(of(&used, 2).emptied, []);
    let (after, _) = copied(&used, &document, &plans);
    let expected = ReadingContent {
        reference: Some("gospel 1:12".to_owned()),
        text: Some("Niadtong panahona.".into()),
        ..old_gospel()
    };
    let gospel = reading_of(item(&after, 2, GOSPEL));
    assert_eq!(*gospel, expected, "nothing the file lacks is touched");
}

#[test]
fn one_of_two_masses_changed_by_hand_is_asked_about_alone() {
    let mut plans = one_plan();
    from_template(&mut plans, 3, &cebuano());
    write_psalm(&mut plans, 2, PSALM, 21, old_psalm());
    let review = review(&usual(), &plans);
    assert_eq!(outcomes(&review, 3), [Outcome::New; 7]);
    assert_eq!(review.open_decisions(), 2, "the verses and the refrain");
    asked(&review, R(1), &[Reason::ChangedByHand]);
    asked(&review, S(0), &[Reason::ChangedByHand]);
}

#[test]
fn hand_written_exchanges_are_one_decision_for_all_their_entries() {
    let mut plans = one_plan();
    let mut gospel = ReadingContent::default();
    gospel.exchanges.closing = vec![exchange(73, Some("Prompt"), "By hand")];
    write_reading(&mut plans, 2, GOSPEL, 21, gospel);
    let mut document = usual();
    let second = response(25, "closing", Some(12), "Amen.");
    document.responses.push(second);
    let open = review(&document, &plans);
    asked(&open, S(3), &[Reason::ChangedByHand]);
    assert_eq!(entry(&open, 2, S(4)).outcome, Outcome::WaitsFor(S(3)));
    let used = answer(&open, &document, &plans, S(3), Answer::UseFile);
    assert_eq!(entry(&used, 2, S(4)).outcome, Outcome::ReplacesOwn);
    let (after, _) = copied(&used, &document, &plans);
    let exchanges = &reading_of(item(&after, 2, GOSPEL)).exchanges;
    assert_eq!(said(&exchanges.closing), ["Pagdayeg kanimo.", "Amen."]);
}

// A review made again.

#[test]
fn a_review_made_again_keeps_the_answers_that_still_apply() {
    let mut plans = one_plan();
    write_reading(&mut plans, 2, FIRST_READING, 21, old_gospel());
    write_reading(&mut plans, 2, GOSPEL, 22, old_gospel());
    let document = document(
        vec![
            reading(10, "first-reading", "Pagbasa."),
            reading(12, "gospel", "Niadtong panahona."),
        ],
        vec![],
    );
    let open = review(&document, &plans);
    let half = answer(&open, &document, &plans, R(0), Answer::UseFile);
    let settled = answer(&half, &document, &plans, R(1), Answer::UseFile);
    assert!(settled.is_settled());

    let mut edited = old_gospel();
    edited.text = Some("Written since".into());
    write_reading(&mut plans, 2, GOSPEL, 23, edited);
    let again = review_with(&document, &plans, settled.choices().clone());
    assert_eq!(entry(&again, 2, R(0)).outcome, Outcome::ReplacesOwn);
    assert_eq!(entry(&again, 2, R(1)).outcome, Outcome::NeedsDecision);
    let dropped = DroppedChoice::Decision {
        plan: plan_id(2),
        entry: R(1),
        question: Question::Replace,
    };
    assert_eq!(again.dropped(), [dropped]);
    let clean = review_with(&document, &plans, again.choices().clone());
    assert_eq!(clean.dropped(), [], "it is said once");
}

#[test]
fn answers_wait_while_their_plan_is_left_out() {
    let mut plans = one_plan();
    write_reading(&mut plans, 2, GOSPEL, 22, old_gospel());
    let document = document(vec![reading(12, "gospel", "Niadtong panahona.")], vec![]);
    let open = review(&document, &plans);
    let settled = answer(&open, &document, &plans, R(0), Answer::Keep);
    let mut choices = settled.choices().clone();
    choices.choose_plan(plan_id(2), false);
    let out = review_with(&document, &plans, choices);
    assert_eq!(out.dropped(), []);
    let mut choices = out.choices().clone();
    choices.choose_plan(plan_id(2), true);
    let back = review_with(&document, &plans, choices);
    assert_eq!(outcomes(&back, 2), [Outcome::Kept]);
}

#[test]
fn a_plan_that_is_gone_drops_its_choices() {
    let mut choices = LiturgyChoices::default();
    choices.choose_plan(plan_id(8), true);
    let review = review_with(&usual(), &one_plan(), choices);
    assert_eq!(review.dropped(), [DroppedChoice::Plan(plan_id(8))]);
}

#[test]
fn an_answer_can_be_taken_back_and_an_impossible_one_is_dropped() {
    let mut plans = one_plan();
    write_reading(&mut plans, 2, GOSPEL, 22, old_gospel());
    let document = document(vec![reading(12, "gospel", "Niadtong panahona.")], vec![]);
    let open_review = review(&document, &plans);
    let settled = answer(&open_review, &document, &plans, R(0), Answer::Keep);
    let mut choices = settled.choices().clone();
    choices.withdraw(plan_id(2), R(0), Question::Replace);
    let back = review_with(&document, &plans, choices);
    assert_eq!(back, open_review);

    let mut choices = LiturgyChoices::default();
    let decision = open(&open_review, 2, R(0));
    choices.answer(plan_id(2), R(0), decision, Answer::LeaveOut);
    let refused = review_with(&document, &plans, choices);
    assert_eq!(refused.dropped().len(), 1);
    assert_eq!(refused.open_decisions(), 1);
}

// Where a reading goes.

#[test]
fn the_first_empty_item_of_several_with_the_role_is_taken() {
    let role = ReadingRole::FirstReading;
    let slots = vec![slot(511, role), slot(512, role), slot(513, role)];
    let mut plans = with_template(&template(500, "Cebuano", slots));
    write_reading(&mut plans, 2, 0, 21, old_gospel());
    let document = document(vec![reading(10, "first-reading", "Pagbasa.")], vec![]);
    let first = review(&document, &plans);
    assert_eq!(outcomes(&first, 2), [Outcome::New]);
    let (after, _) = copied(&first, &document, &plans);
    let text = reading_of(item(&after, 2, 1)).text.clone();
    assert_eq!(text, Some("Pagbasa.".into()));
    let again = review(&document, &after);
    assert_eq!(outcomes(&again, 2), [Outcome::Unchanged]);
}

#[test]
fn several_filled_items_with_the_role_are_asked_about() {
    let role = ReadingRole::FirstReading;
    let slots = vec![slot(511, role), slot(512, role)];
    let mut plans = with_template(&template(500, "Cebuano", slots));
    write_reading(&mut plans, 2, 0, 21, old_gospel());
    write_reading(&mut plans, 2, 1, 22, old_gospel());
    let document = document(vec![reading(10, "first-reading", "Pagbasa.")], vec![]);
    let open = review(&document, &plans);
    let answers = asked(&open, R(0), &[Reason::SeveralItems]);
    let put = |position| Answer::PutIn {
        item: item(&plans, 2, position).id(),
        part: Part::Passage,
    };
    assert_eq!(answers, [put(0), put(1), Answer::LeaveOut]);
    // The words there were written by hand, which is a decision of its own.
    let placed = answer(&open, &document, &plans, R(0), put(1));
    asked(&placed, R(0), &[Reason::ChangedByHand]);
}

fn sections(plans: &MassPlans) -> Vec<Answer> {
    let sections = plan(plans, 2).sections().sections().iter();
    sections.map(|it| Answer::AddTo(it.id())).collect()
}

#[test]
fn a_reading_without_an_item_can_be_added_to_a_section_with_its_responses() {
    let plans = with_template(&template(500, "Cebuano", vec![]));
    let document = document(
        vec![reading(11, "responsorial-psalm", "Bersikulo.")],
        vec![response(21, "psalm-refrain", Some(11), "Bulahan sila.")],
    );
    let open = review(&document, &plans);
    let answers = asked(&open, R(0), &[Reason::NoItem]);
    assert_eq!(answers, [sections(&plans)[0], Answer::LeaveOut]);
    assert_eq!(entry(&open, 2, S(0)).outcome, Outcome::WaitsFor(R(0)));

    let added = answer(&open, &document, &plans, R(0), answers[0]);
    assert_eq!(outcomes(&added, 2), [Outcome::New; 2]);
    let (after, _) = copied(&added, &document, &plans);
    let psalm = item(&after, 2, 0);
    assert_eq!(psalm.title().for_operator(), "Responsorial Psalm");
    assert_eq!(psalm_of(psalm).refrain.as_deref(), Some("Bulahan sila."));
    let again = review(&document, &after);
    assert_eq!(outcomes(&again, 2), [Outcome::Unchanged; 2]);
}

#[test]
fn a_reading_left_out_takes_its_responses_with_it() {
    let plans = with_template(&template(500, "Cebuano", vec![]));
    let document = document(
        vec![reading(11, "responsorial-psalm", "Bersikulo.")],
        vec![response(21, "psalm-refrain", Some(11), "Bulahan sila.")],
    );
    let open = review(&document, &plans);
    let out = answer(&open, &document, &plans, R(0), Answer::LeaveOut);
    assert_eq!(outcomes(&out, 2), [Outcome::LeftOut; 2]);
    assert_eq!(copied(&out, &document, &plans).1, 0);
}

#[test]
fn an_unknown_reading_role_is_asked_and_never_guessed() {
    let plans = one_plan();
    let document = document(vec![reading(10, "Gospel", "Niadtong panahona.")], vec![]);
    let open = review(&document, &plans);
    let answers = asked(&open, R(0), &[Reason::UnknownRole]);
    let put = |position| Answer::PutIn {
        item: item(&plans, 2, position).id(),
        part: Part::Passage,
    };
    let expected = [
        put(FIRST_READING),
        put(PSALM),
        put(GOSPEL),
        Answer::LeaveOut,
    ];
    assert_eq!(answers, expected);
    let placed = answer(&open, &document, &plans, R(0), put(GOSPEL));
    let (after, _) = copied(&placed, &document, &plans);
    let again = review(&document, &after);
    assert_eq!(outcomes(&again, 2), [Outcome::Unchanged]);
}

// The combinations of docs/contracts/README.md, section 14.

#[test]
fn a_reading_role_that_comes_twice_is_asked_for_both() {
    let plans = one_plan();
    let document = document(
        vec![
            reading(12, "gospel", "Mas taas."),
            reading(13, "gospel", "Mas mubo."),
        ],
        vec![],
    );
    let open = review(&document, &plans);
    let gospel = Answer::PutIn {
        item: item(&plans, 2, GOSPEL).id(),
        part: Part::Passage,
    };
    for place in [R(0), R(1)] {
        assert!(asked(&open, place, &[Reason::RoleRepeated]).contains(&gospel));
    }
    let one = answer(&open, &document, &plans, R(1), gospel);
    let rest = asked(&one, R(0), &[Reason::RoleRepeated]);
    assert!(!rest.contains(&gospel), "its place is taken");
    let done = answer(&one, &document, &plans, R(0), Answer::LeaveOut);
    let (after, _) = copied(&done, &document, &plans);
    let text = reading_of(item(&after, 2, GOSPEL)).text.clone();
    assert_eq!(text, Some("Mas mubo.".into()));
}

fn refrain_places(plans: &MassPlans) -> [Answer; 2] {
    let put = Answer::PutIn {
        item: item(plans, 2, PSALM).id(),
        part: Part::Refrain,
    };
    [put, Answer::LeaveOut]
}

#[test]
fn a_response_that_follows_nothing_is_asked() {
    let plans = one_plan();
    let mut document = usual();
    document.responses[0].follows = None;
    let open = review(&document, &plans);
    let answers = asked(&open, S(0), &[Reason::FollowsNothing]);
    assert_eq!(answers, refrain_places(&plans));
    let put = answer(&open, &document, &plans, S(0), answers[0]);
    assert!(put.is_settled());
    let (after, _) = copied(&put, &document, &plans);
    let again = review(&document, &after);
    assert_eq!(outcomes(&again, 2), [Outcome::Unchanged; 7]);
}

#[test]
fn a_refrain_after_a_gospel_is_asked() {
    let plans = one_plan();
    let mut document = usual();
    document.responses[0].follows = Some(id(12));
    let open = review(&document, &plans);
    let answers = asked(&open, S(0), &[Reason::DoesNotFit]);
    assert_eq!(answers, refrain_places(&plans));
}

#[test]
fn an_unknown_response_role_is_asked_with_every_place_of_a_response() {
    let plans = one_plan();
    let mut document = usual();
    document.responses[0].role = Named::<ResponsePlace>::from_name("greeting".to_owned());
    let answers = asked(&review(&document, &plans), S(0), &[Reason::UnknownRole]);
    let gospel = item(&plans, 2, GOSPEL).id();
    let put = |part| Answer::PutIn { item: gospel, part };
    assert!(answers.contains(&refrain_places(&plans)[0]));
    assert!(answers.contains(&put(Part::Closing)));
    assert!(!answers.contains(&put(Part::Acclamation)), "taken");
    assert!(!answers.contains(&put(Part::Passage)));
}

#[test]
fn a_second_refrain_or_acclamation_is_asked_for_both() {
    let plans = one_plan();
    let mut document = usual();
    let refrain = response(26, "psalm-refrain", Some(11), "Laing tubag.");
    let acclamation = response(27, "acclamation", Some(12), "Laing aleluya.");
    document.responses.extend([refrain, acclamation]);
    let open = review(&document, &plans);
    for place in [S(0), S(1), S(4), S(5)] {
        asked(&open, place, &[Reason::SecondOfItsKind]);
    }
    let [put, out] = refrain_places(&plans);
    let one = answer(&open, &document, &plans, S(4), put);
    assert_eq!(asked(&one, S(0), &[Reason::SecondOfItsKind]), [out]);
}

/// Answers the only decision of usual() after `change` with the file's words.
fn asked_once(place: EntryPlace, reason: Reason, change: impl FnOnce(&mut LiturgyDocument)) {
    let plans = one_plan();
    let mut document = usual();
    change(&mut document);
    let open = review(&document, &plans);
    let answers = asked(&open, place, &[reason]);
    assert_eq!(answers, [Answer::UseFile, Answer::LeaveOut]);
    assert_eq!(open.open_decisions(), 1);
    let out = answer(&open, &document, &plans, place, Answer::LeaveOut);
    assert_eq!(entry(&out, 2, place).outcome, Outcome::LeftOut);
    let used = answer(&open, &document, &plans, place, Answer::UseFile);
    let (after, _) = copied(&used, &document, &plans);
    let again = review(&document, &after);
    assert_eq!(outcomes(&again, 2), [Outcome::Unchanged; 7]);
}

#[test]
fn a_prompt_on_a_refrain_is_asked() {
    asked_once(S(0), Reason::PromptWithoutPlace, |document| {
        document.responses[0].prompt = Some("Prompt".into());
    });
}

#[test]
fn a_prompt_on_an_acclamation_is_asked() {
    asked_once(S(1), Reason::PromptWithoutPlace, |document| {
        document.responses[1].prompt = Some("Prompt".into());
    });
}

#[test]
fn a_title_on_a_psalm_is_asked() {
    asked_once(R(1), Reason::TitleWithoutPlace, |document| {
        document.readings[1].title = Some("Title".to_owned());
    });
}

#[test]
fn a_prompt_speaker_without_a_prompt_is_asked() {
    asked_once(S(3), Reason::PromptSpeakerWithoutPrompt, |document| {
        document.responses[3].prompt_speaker = Some(Named::Known(PromptSpeaker::Lector));
    });
}

#[test]
fn an_unknown_prompt_speaker_is_asked() {
    asked_once(S(2), Reason::UnknownPromptSpeaker, |document| {
        document.responses[2].prompt_speaker = Some(Named::Other("bishop".to_owned()));
    });
}

#[test]
fn an_unknown_speaker_is_asked() {
    asked_once(S(3), Reason::UnknownSpeaker, |document| {
        document.responses[3].speaker = Some(Named::Other("children".to_owned()));
    });
}

#[test]
fn a_speaker_on_a_refrain_is_asked_unless_it_is_everyone() {
    asked_once(S(0), Reason::SpeakerWithoutPlace, |document| {
        document.responses[0].speaker = Some(Named::Known(ResponseSpeaker::Choir));
    });
    let mut document = usual();
    document.responses[0].speaker = Some(Named::Known(ResponseSpeaker::All));
    assert!(review(&document, &one_plan()).is_settled());
}

#[test]
fn a_response_without_a_language_is_asked_even_when_its_reading_has_one() {
    let mut document = usual();
    document.responses[0].language = None;
    let review = review(&document, &one_plan());
    assert_eq!(review.language().expect("asked").entries, [S(0)]);
}

#[test]
fn a_response_in_another_language_than_its_reading_is_asked() {
    let mut document = usual();
    document.readings[1].language = Some(EntryLanguage::named("en".to_owned()));
    let plans = one_plan();
    let answers = asked(&review(&document, &plans), S(0), &[Reason::OtherLanguage]);
    assert_eq!(answers, refrain_places(&plans));
}

#[test]
fn an_exchange_waits_for_another_whose_speaker_is_asked() {
    let mut document = usual();
    let mut second = response(25, "closing", Some(12), "Amen.");
    second.speaker = Some(Named::Other("children".to_owned()));
    document.responses.push(second);
    let plans = one_plan();
    let open = review(&document, &plans);
    assert_eq!(entry(&open, 2, S(3)).outcome, Outcome::WaitsFor(S(4)));
    let out = answer(&open, &document, &plans, S(4), Answer::LeaveOut);
    let (after, _) = copied(&out, &document, &plans);
    let exchanges = &reading_of(item(&after, 2, GOSPEL)).exchanges;
    assert_eq!(said(&exchanges.closing), ["Pagdayeg kanimo."]);
}

/// The most items a list of a file may have (docs/contracts/README.md,
/// section 8).
const LONGEST_LIST: usize = 4096;

#[test]
fn the_largest_document_is_matched_with_ten_plans() {
    let mut plans = one_plan();
    for n in 3..12 {
        from_template(&mut plans, n, &cebuano());
    }
    let mut readings = usual().readings;
    readings.extend((3..LONGEST_LIST).map(|n| reading(100 + n, "vigil", &format!("Text {n}"))));
    let responses = (0..LONGEST_LIST)
        .map(|n| match n % 2 {
            0 => response(10_000 + n, "closing", Some(12), &format!("Answer {n}")),
            _ => response(10_000 + n, "closing", None, &format!("Answer {n}")),
        })
        .collect();
    let document = LiturgyDocument {
        readings,
        responses,
        ..usual()
    };
    let started = std::time::Instant::now();
    let review = review(&document, &plans);
    // Comparing every entry with every other one takes minutes.
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    let asked = LONGEST_LIST - 3 + LONGEST_LIST / 2;
    assert_eq!(review.open_decisions(), 10 * asked);
}

#[test]
fn private_words_stay_out_of_debug_text() {
    let mut plans = one_plan();
    let secret = PrivateText::from("Secret");
    let content = ReadingContent {
        text: Some(secret),
        ..ReadingContent::default()
    };
    write_reading(&mut plans, 2, GOSPEL, 21, content);
    let review = review(&usual(), &plans);
    open(&review, 2, R(2));
    assert!(!format!("{review:?}").contains("Secret"));
}

#[test]
fn an_item_is_one_place_for_each_part() {
    let plans = one_plan();
    let review = review(&usual(), &plans);
    let mut places: Vec<(MassItemId, Part)> = Vec::new();
    for entry in &of(&review, 2).entries {
        let Some(Slot {
            target: Target::Item(item),
            part,
        }) = entry.place
        else {
            panic!("{entry:?}");
        };
        places.push((item, part));
    }
    let count = places.len();
    places.sort();
    places.dedup();
    assert_eq!(places.len(), count);
}
