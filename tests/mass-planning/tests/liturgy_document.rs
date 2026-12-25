//! T3.14 acceptance tests: the document of a Liturgy import and its checks.

use domain::civil::CivilDate;
use domain::identity::EntityId;
use domain::mass_planning::ReadingRole;
use domain::mass_planning::liturgy_import::{
    EntryLanguage, EntryPlace, ImportReading, ImportResponse, LiturgyCelebration, LiturgyDocument,
    LiturgyProblem, Named, ResponsePlace, validate_liturgy,
};
use domain::private_text::PrivateText;
use domain::reusable_content::{PromptSpeaker, ResponseSpeaker};

fn id(n: u32) -> EntityId {
    EntityId::parse(&format!("00000000-0000-4000-8000-{n:012}")).expect("id")
}

fn reading(n: u32, role: &str, text: &str) -> ImportReading {
    ImportReading {
        id: id(n),
        role: Named::<ReadingRole>::from_name(role.to_owned()),
        language: None,
        citation: None,
        title: None,
        text: PrivateText::from(text),
    }
}

fn response(n: u32, role: &str, follows: Option<u32>) -> ImportResponse {
    ImportResponse {
        id: id(n),
        role: Named::<ResponsePlace>::from_name(role.to_owned()),
        language: None,
        follows: follows.map(id),
        prompt_speaker: None,
        prompt: None,
        speaker: None,
        text: "Amen.".to_owned(),
    }
}

fn document() -> LiturgyDocument {
    LiturgyDocument {
        id: id(1),
        source: None,
        celebration: LiturgyCelebration {
            id: id(2),
            date: CivilDate::new(2026, 8, 23).expect("date"),
            title: "21st Sunday in Ordinary Time".to_owned(),
        },
        readings: vec![
            reading(3, "first-reading", "Passage."),
            reading(4, "responsorial-psalm", "Verse."),
        ],
        responses: vec![response(5, "psalm-refrain", Some(4))],
    }
}

fn verses(text: &str) -> Vec<String> {
    let verses = reading(3, "sequence", text).verses();
    verses
        .iter()
        .map(|verse| verse.for_operator().to_owned())
        .collect()
}

#[test]
fn a_document_with_readings_and_responses_has_no_problem() {
    assert_eq!(validate_liturgy(&document()), []);
}

#[test]
fn every_problem_is_reported_with_its_place() {
    let mut broken = document();
    broken.readings[1].id = id(3);
    broken.responses[0].follows = Some(id(99));
    let problems = validate_liturgy(&broken);
    assert_eq!(
        problems,
        [
            LiturgyProblem::DuplicateId {
                place: EntryPlace::Reading(1),
                id: id(3),
            },
            LiturgyProblem::UnknownReading {
                response: 0,
                id: id(99),
            },
        ]
    );
    let pointers: Vec<String> = problems.iter().map(LiturgyProblem::pointer).collect();
    assert_eq!(pointers, ["/readings/1/id", "/responses/0/follows"]);
}

#[test]
fn a_response_cannot_follow_itself_or_another_response() {
    let mut document = document();
    document.responses.push(response(6, "closing", Some(6)));
    document.responses.push(response(7, "closing", Some(5)));
    assert_eq!(
        validate_liturgy(&document),
        [
            LiturgyProblem::UnknownReading {
                response: 1,
                id: id(6),
            },
            LiturgyProblem::UnknownReading {
                response: 2,
                id: id(5),
            },
        ]
    );
}

#[test]
fn a_document_without_a_reading_is_refused() {
    let mut empty = document();
    empty.readings.clear();
    empty.responses.clear();
    assert_eq!(validate_liturgy(&empty), [LiturgyProblem::NoReading]);
}

#[test]
fn a_response_and_a_reading_cannot_share_an_identity() {
    let mut shared = document();
    shared.responses[0].id = id(4);
    assert_eq!(
        validate_liturgy(&shared),
        [LiturgyProblem::DuplicateId {
            place: EntryPlace::Response(0),
            id: id(4),
        }]
    );
}

#[test]
fn a_response_finds_the_reading_it_follows() {
    let document = document();
    let followed = document.followed_by(&document.responses[0]);
    assert_eq!(followed, Some(&document.readings[1]));
    assert_eq!(document.followed_by(&response(6, "greeting", None)), None);
}

#[test]
fn roles_of_the_contract_are_known_and_others_are_kept_as_written() {
    for (name, role) in [
        ("first-reading", ReadingRole::FirstReading),
        ("responsorial-psalm", ReadingRole::ResponsorialPsalm),
        ("second-reading", ReadingRole::SecondReading),
        ("gospel-acclamation", ReadingRole::GospelAcclamation),
        ("gospel", ReadingRole::Gospel),
    ] {
        assert_eq!(reading(3, name, "x").role, Named::Known(role));
    }
    for (name, place) in [
        ("psalm-refrain", ResponsePlace::PsalmRefrain),
        ("acclamation", ResponsePlace::Acclamation),
        ("opening", ResponsePlace::Opening),
        ("closing", ResponsePlace::Closing),
    ] {
        assert_eq!(response(3, name, None).role, Named::Known(place));
    }
    for name in ["Gospel", " gospel", "opening"] {
        let role = reading(3, name, "x").role;
        assert_eq!(role, Named::Other(name.to_owned()));
    }
}

#[test]
fn speakers_of_the_contract_are_known_and_others_are_kept_as_written() {
    for (name, speaker) in [
        ("priest", PromptSpeaker::Priest),
        ("deacon", PromptSpeaker::Deacon),
        ("lector", PromptSpeaker::Lector),
        ("cantor", PromptSpeaker::Cantor),
        ("commentator", PromptSpeaker::Commentator),
    ] {
        let named = Named::<PromptSpeaker>::from_name(name.to_owned());
        assert_eq!(named, Named::Known(speaker));
    }
    for (name, speaker) in [
        ("all", ResponseSpeaker::All),
        ("choir", ResponseSpeaker::Choir),
        ("cantor", ResponseSpeaker::Cantor),
    ] {
        let named = Named::<ResponseSpeaker>::from_name(name.to_owned());
        assert_eq!(named, Named::Known(speaker));
    }
    let bishop = "bishop".to_owned();
    assert_eq!(
        Named::<PromptSpeaker>::from_name(bishop.clone()),
        Named::Other(bishop)
    );
    let priest = "priest".to_owned();
    assert_eq!(
        Named::<ResponseSpeaker>::from_name(priest.clone()),
        Named::Other(priest)
    );
}

#[test]
fn a_language_is_read_from_a_code_or_a_name() {
    for (written, name) in [
        ("ceb", "Cebuano"),
        ("Bisaya", "Cebuano"),
        ("EN", "English"),
        (" en ", "English"),
        ("eng", "English"),
        ("tl", "Tagalog"),
        ("tgl", "Tagalog"),
        ("fil", "Tagalog"),
        ("Filipino", "Tagalog"),
        ("la", "Latin"),
        ("lat", "Latin"),
        ("hil", "Hiligaynon"),
        ("war", "Waray"),
        ("ilo", "Ilocano"),
        ("pam", "Kapampangan"),
        ("bik", "Bikol"),
        ("bcl", "Bikol"),
        ("pag", "Pangasinan"),
        ("cbk", "Chavacano"),
        ("es", "Spanish"),
        ("spa", "Spanish"),
        ("it", "Italian"),
        ("ita", "Italian"),
        ("ko", "Korean"),
        ("kor", "Korean"),
        ("zh", "Chinese (Mandarin)"),
        ("zho", "Chinese (Mandarin)"),
        ("cmn", "Chinese (Mandarin)"),
    ] {
        match EntryLanguage::named(written.to_owned()) {
            EntryLanguage::Listed(language) => assert_eq!(language.name(), name, "{written}"),
            other => panic!("{written}: {other:?}"),
        }
    }
}

#[test]
fn a_language_ordo_does_not_have_is_kept_as_written() {
    for written in ["Klingon", "en-PH", "fr"] {
        assert_eq!(
            EntryLanguage::named(written.to_owned()),
            EntryLanguage::NotUnderstood(written.to_owned())
        );
    }
}

#[test]
fn verses_are_the_paragraphs_of_the_text_whatever_the_role() {
    let text = "\nOne\nand more\n\n \nTwo\n";
    assert_eq!(verses(text), ["One\nand more", "Two"]);
    let windows = "One\r\nand more\r\n\r\nTwo\r\n";
    assert_eq!(verses(windows), ["One\r\nand more", "Two"]);
}

#[test]
fn words_only_the_operator_reads_stay_out_of_debug_text() {
    let mut document = document();
    document.responses[0].prompt = Some(PrivateText::from("Secret prompt"));
    document.readings[0].text = PrivateText::from("Secret passage");
    assert!(!format!("{document:?}").contains("Secret"));
}
