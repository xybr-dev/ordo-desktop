//! T3.14 storage acceptance tests: reading a liturgy-import `.ordo` file.
//! Archives are built in memory or in a unique temporary directory; nothing
//! reads or writes real Parish data.

use std::fs;
use std::path::{Path, PathBuf};

use domain::identity::EntityId;
use domain::mass_planning::ReadingRole;
use domain::mass_planning::liturgy_import::{
    EntryLanguage, ImportReading, ImportResponse, LiturgyDocument, Named, ResponsePlace,
};
use domain::private_text::PrivateText;
use domain::reusable_content::{PromptSpeaker, ResponseSpeaker};
use domain::song_library::languages;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use storage::exchange::{
    Finding, FindingCode, InspectLimits, LiturgyImportRead, ManifestOverrides, SongImportRead,
    pack_for_tests, read_liturgy_import, read_liturgy_import_bytes, read_song_import_bytes,
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Fixtures the schema accepts and the reader refuses: rules JSON Schema
/// cannot state.
const READER_ONLY_REJECTIONS: [&str; 4] = [
    "duplicate-id.reject.json",
    "impossible-date.reject.json",
    "missing-reference.reject.json",
    "tampered-hash.reject.json",
];

fn limits() -> InspectLimits {
    InspectLimits::default()
}

fn path(relative: &str) -> PathBuf {
    Path::new(ROOT).join(relative)
}

fn json_of(path: &Path) -> Value {
    let text = fs::read_to_string(path).expect("readable file");
    serde_json::from_str(&text).expect("json")
}

/// The v2 fixtures whose names end in `suffix`, by name.
fn fixtures(suffix: &str) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> =
        fs::read_dir(path("tests/fixtures/liturgy-import/contract"))
            .expect("fixture directory")
            .map(|entry| entry.expect("entry").path())
            .map(|path| {
                let name = path.file_name().expect("name").to_string_lossy();
                (name.into_owned(), path)
            })
            .filter(|(name, _)| name.ends_with(suffix))
            .collect();
    found.sort();
    found
}

fn representative() -> Value {
    json_of(&path(
        "tests/fixtures/liturgy-import/contract/representative.valid.json",
    ))
}

fn pack_as(kind: &str, version: u64, payload: &Value) -> Vec<u8> {
    let manifest = ManifestOverrides {
        kind: Some(kind.to_owned()),
        schema_version: Some(version),
        ..ManifestOverrides::default()
    };
    pack_for_tests(&manifest, &serde_json::to_vec(payload).expect("json"), &[])
}

fn pack(payload: &Value) -> Vec<u8> {
    pack_as("liturgy-import", 2, payload)
}

fn read(payload: &Value) -> LiturgyImportRead {
    read_liturgy_import_bytes(&pack(payload), &limits())
}

fn valid(read: LiturgyImportRead) -> LiturgyDocument {
    match read {
        LiturgyImportRead::Valid(document) => document,
        other => panic!("expected Valid, got {other:?}"),
    }
}

fn invalid(read: LiturgyImportRead) -> Vec<Finding> {
    match read {
        LiturgyImportRead::Invalid(findings) => findings,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

/// Each finding's code and pointer.
fn places(findings: &[Finding]) -> Vec<(FindingCode, &str)> {
    findings
        .iter()
        .map(|finding| (finding.code, finding.pointer.as_str()))
        .collect()
}

/// Gives the first reading `text` and its right hash.
fn with_text(text: &str) -> Value {
    let mut payload = representative();
    let hash: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    payload["readings"][0]["text"] = json!(text);
    payload["readings"][0]["text_sha256"] = json!(hash);
    payload
}

#[test]
fn every_valid_fixture_is_read() {
    let files = fixtures(".valid.json");
    assert_eq!(files.len(), 3);
    for (name, path) in files {
        let read = read(&json_of(&path));
        assert!(
            matches!(read, LiturgyImportRead::Valid(_)),
            "{name}: {read:?}"
        );
    }
}

#[test]
fn every_reject_fixture_fails_with_only_its_expected_code() {
    let files = fixtures(".reject.json");
    assert_eq!(files.len(), 8);
    for (name, path) in files {
        let expected = match fs::read_to_string(path.with_extension("expect"))
            .expect("expect file")
            .trim()
        {
            "schema" => FindingCode::Schema,
            "unsupported-version" => FindingCode::UnsupportedVersion,
            "missing-reference" => FindingCode::MissingReference,
            "hash-mismatch" => FindingCode::HashMismatch,
            other => panic!("unknown expectation {other}"),
        };
        let findings = invalid(read(&json_of(&path)));
        assert!(!findings.is_empty(), "{name}");
        assert!(
            findings.iter().all(|finding| finding.code == expected),
            "{name}: {findings:?}"
        );
    }
}

#[test]
fn the_schema_and_the_reader_agree_on_every_fixture() {
    let schema = json_of(&path("contracts/liturgy-import/v2.schema.json"));
    let validator = jsonschema::validator_for(&schema).expect("schema compiles");
    for (name, path) in fixtures(".json") {
        let payload = json_of(&path);
        let accepted = matches!(read(&payload), LiturgyImportRead::Valid(_));
        let expected = accepted || READER_ONLY_REJECTIONS.contains(&name.as_str());
        assert_eq!(validator.is_valid(&payload), expected, "{name}");
    }
}

#[test]
fn the_contract_example_is_the_minimal_fixture() {
    assert_eq!(
        json_of(&path("contracts/liturgy-import/examples/minimal-v2.json")),
        json_of(&path(
            "tests/fixtures/liturgy-import/contract/minimal.valid.json"
        ))
    );
}

#[test]
fn the_document_holds_what_the_file_says() {
    let document = valid(read(&representative()));
    assert_eq!(
        document.source.as_deref(),
        Some("Parish worksheet (sample)")
    );
    assert_eq!(document.celebration.date.to_string(), "2026-08-23");
    let titles: Vec<Option<&str>> = document
        .readings
        .iter()
        .map(|reading| reading.title.as_deref())
        .collect();
    assert_eq!(
        titles,
        [
            Some("Pagbasa gikan sa Basahon ni Propeta Isaias"),
            None,
            Some("Ang Mabuting Balita ayon kay San Mateo"),
            None,
        ]
    );
    assert_eq!(document.readings[1].verses().len(), 2);
    let refrain = &document.responses[1];
    assert_eq!(document.followed_by(refrain), Some(&document.readings[1]));
    let prompt = document.responses[2].prompt.as_ref().expect("prompt");
    assert_eq!(prompt.for_operator(), "Sumainyo ang Panginoon.");
}

#[test]
fn a_reading_and_a_response_hold_every_member_of_the_file() {
    let id = |n: u32| EntityId::parse(&format!("00000000-0000-4000-8000-{n:012}")).expect("id");
    let tagalog = languages()
        .iter()
        .find(|language| language.name() == "Tagalog")
        .expect("listed");
    let document = valid(read(&representative()));
    assert_eq!(
        document.readings[2],
        ImportReading {
            id: id(114),
            role: Named::Known(ReadingRole::Gospel),
            language: Some(EntryLanguage::Listed(*tagalog)),
            citation: Some("Matthew 16:13-20".to_owned()),
            title: Some("Ang Mabuting Balita ayon kay San Mateo".to_owned()),
            text: PrivateText::from("Kayo naman, ano ang sabi ninyo kung sino ako?"),
        }
    );
    assert_eq!(
        document.responses[2],
        ImportResponse {
            id: id(122),
            role: Named::Known(ResponsePlace::Opening),
            language: Some(EntryLanguage::Listed(*tagalog)),
            follows: Some(id(114)),
            prompt_speaker: Some(Named::Known(PromptSpeaker::Deacon)),
            prompt: Some(PrivateText::from("Sumainyo ang Panginoon.")),
            speaker: Some(Named::Known(ResponseSpeaker::All)),
            text: "At sumaiyo rin.".to_owned(),
        }
    );
}

#[test]
fn a_speaker_can_be_left_out_or_unknown() {
    let mut payload = representative();
    payload["responses"][2]["prompt_speaker"] = json!("bishop");
    payload["responses"][2]["speaker"] = json!("children");
    let document = valid(read(&payload));
    let unknown = &document.responses[2];
    let bishop = Named::Other("bishop".to_owned());
    let children = Named::Other("children".to_owned());
    assert_eq!(unknown.prompt_speaker, Some(bishop));
    assert_eq!(unknown.speaker, Some(children));
    let closing = &document.responses[4];
    assert_eq!((&closing.prompt_speaker, &closing.speaker), (&None, &None));
}

#[test]
fn one_file_can_hold_two_languages_and_entries_without_one() {
    let document = valid(read(&representative()));
    let languages: Vec<Option<&str>> = document
        .readings
        .iter()
        .map(|reading| match &reading.language {
            Some(EntryLanguage::Listed(language)) => Some(language.name()),
            Some(other) => panic!("{other:?}"),
            None => None,
        })
        .collect();
    assert_eq!(
        languages,
        [Some("Cebuano"), Some("Cebuano"), Some("Tagalog"), None]
    );
}

#[test]
fn an_unknown_role_or_language_is_kept_as_written() {
    let mut payload = representative();
    payload["readings"][0]["language"] = json!("Klingon");
    let document = valid(read(&payload));
    assert_eq!(
        document.readings[3].role,
        Named::Other("sequence".to_owned())
    );
    assert_eq!(
        document.responses[0].role,
        Named::Other("greeting-response".to_owned())
    );
    assert_eq!(
        document.readings[0].language,
        Some(EntryLanguage::NotUnderstood("Klingon".to_owned()))
    );
}

#[test]
fn shape_problems_are_all_reported_with_their_places() {
    let mut payload = representative();
    payload["extra"] = json!(1);
    payload["celebration"]["date"] = json!("2026-02-30");
    payload["readings"][1]["text"] = json!(" ");
    payload["responses"][2]["prompt"] = json!(null);
    let findings = invalid(read(&payload));
    let mut places = places(&findings);
    places.sort_by_key(|(_, pointer)| *pointer);
    assert_eq!(
        places,
        [
            (FindingCode::Schema, "/celebration/date"),
            (FindingCode::Schema, "/extra"),
            (FindingCode::Schema, "/readings/1/text"),
            (FindingCode::Schema, "/responses/2/prompt"),
        ]
    );
}

#[test]
fn a_wrong_hash_a_missing_reference_and_a_doubled_identity_are_reported_together() {
    let mut payload = representative();
    payload["readings"][0]["text_sha256"] = json!("0".repeat(64));
    payload["readings"][2]["id"] = payload["readings"][0]["id"].clone();
    payload["responses"][1]["follows"] = json!("00000000-0000-4000-8000-000000000199");
    let findings = invalid(read(&payload));
    let places = places(&findings);
    for expected in [
        (FindingCode::HashMismatch, "/readings/0/text_sha256"),
        (FindingCode::Schema, "/readings/2/id"),
        (FindingCode::MissingReference, "/responses/1/follows"),
    ] {
        assert!(places.contains(&expected), "{places:?}");
    }
}

#[test]
fn following_a_response_or_itself_is_a_missing_reference() {
    for followed in [1, 2] {
        let mut payload = representative();
        payload["responses"][2]["follows"] = payload["responses"][followed]["id"].clone();
        let findings = invalid(read(&payload));
        assert_eq!(
            places(&findings),
            [(FindingCode::MissingReference, "/responses/2/follows")]
        );
    }
}

#[test]
fn text_is_kept_byte_for_byte() {
    // CRLF line ends, a decomposed letter and outer spaces.
    let text = " Gin\u{6f}\u{301}o,\r\nmaawa ka. \r\n";
    let document = valid(read(&with_text(text)));
    assert_eq!(document.readings[0].text.for_operator(), text);
}

#[test]
fn a_very_long_text_is_read_whole() {
    let text: String = (0..100_000).map(|line| format!("Line {line}\n")).collect();
    let document = valid(read(&with_text(&text)));
    assert_eq!(document.readings[0].text.for_operator(), text);
}

#[test]
fn a_truncated_or_over_limit_container_is_invalid() {
    let bytes = pack(&representative());
    let half = &bytes[..bytes.len() / 2];
    let findings = invalid(read_liturgy_import_bytes(half, &limits()));
    assert_eq!(places(&findings), [(FindingCode::Container, "")]);
    for small in [
        InspectLimits {
            max_archive: 10,
            ..limits()
        },
        InspectLimits {
            max_payload: 10,
            ..limits()
        },
    ] {
        let findings = invalid(read_liturgy_import_bytes(&bytes, &small));
        assert_eq!(places(&findings), [(FindingCode::Container, "")]);
    }
}

#[test]
fn another_version_is_refused_with_the_compatible_version_message() {
    let v1 = json_of(&path("contracts/liturgy-import/examples/minimal.json"));
    for version in [1, 3] {
        let bytes = pack_as("liturgy-import", version, &v1);
        assert_eq!(
            read_liturgy_import_bytes(&bytes, &limits()),
            LiturgyImportRead::Unsupported {
                message: format!(
                    "requires an Ordo version supporting liturgy-import v{version}; this build supports v2"
                )
            }
        );
    }
}

#[test]
fn a_song_file_and_a_liturgy_file_are_told_apart() {
    let song = json_of(&path("contracts/song-import/examples/minimal-v2.json"));
    let song = pack_as("song-import", 2, &song);
    let findings = invalid(read_liturgy_import_bytes(&song, &limits()));
    assert_eq!(places(&findings), [(FindingCode::WrongKind, "")]);
    match read_song_import_bytes(&pack(&representative()), &limits()) {
        SongImportRead::Invalid(findings) => {
            assert_eq!(places(&findings), [(FindingCode::WrongKind, "")]);
        }
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn assets_are_refused_by_the_name_of_the_kind() {
    let manifest = ManifestOverrides {
        kind: Some("liturgy-import".to_owned()),
        ..ManifestOverrides::default()
    };
    let payload = serde_json::to_vec(&representative()).expect("json");
    let bytes = pack_for_tests(&manifest, &payload, &[("assets/a.png", &[1])]);
    let findings = invalid(read_liturgy_import_bytes(&bytes, &limits()));
    assert_eq!(findings[0].message, "liturgy-import v2 carries no assets");
}

#[test]
fn a_file_is_read_from_its_path_with_the_same_limits() {
    let dir = std::env::temp_dir().join(format!("ordo-liturgy-import-read-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("temporary directory");
    let file = dir.join("liturgy.ordo");
    let bytes = pack(&representative());
    fs::write(&file, &bytes).expect("write");
    let whole = read_liturgy_import(&file, &limits());
    let small = InspectLimits {
        max_archive: 10,
        ..limits()
    };
    let refused = read_liturgy_import(&file, &small);
    let missing = read_liturgy_import(&dir.join("missing.ordo"), &limits());
    fs::remove_dir_all(&dir).expect("clean up");
    assert_eq!(whole, read_liturgy_import_bytes(&bytes, &limits()));
    assert_eq!(places(&invalid(refused)), [(FindingCode::Container, "")]);
    assert_eq!(places(&invalid(missing)), [(FindingCode::Unreadable, "")]);
}
