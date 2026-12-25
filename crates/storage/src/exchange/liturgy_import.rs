//! Decoding the liturgy-import v2 payload into the domain's document.
//!
//! One pass over the JSON collects every shape problem. Only a clean shape goes
//! on to the text hashes and the domain's whole-document validation.

use std::path::Path;

use domain::civil::CivilDate;
use domain::identity::EntityId;
use domain::mass_planning::ReadingRole;
use domain::mass_planning::liturgy_import::{
    EntryLanguage, ImportReading, ImportResponse, LiturgyCelebration, LiturgyDocument,
    LiturgyProblem, Named, ResponsePlace, validate_liturgy,
};
use domain::private_text::PrivateText;
use domain::reusable_content::{PromptSpeaker, ResponseSpeaker};
use serde_json::{Map, Value};

use super::container::{InspectLimits, Refusal, sha256_hex};
use super::findings::{Finding, FindingCode, report};
use super::payload::{self, Pattern, Reader, at, child};

const KIND: &str = "liturgy-import";
const VERSION: u64 = 2;

/// The outcome of reading one `.ordo` file as a Liturgy import.
// A document is produced once per file read; boxing it would cost the callers
// a deref for no gain.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LiturgyImportRead {
    /// Every check passed; the typed document is ready to review.
    Valid(LiturgyDocument),
    /// The file is malformed, unsafe, tampered with, of another kind
    /// ([`FindingCode::WrongKind`]) or breaks the contract; the document is
    /// excluded whole (Decision 223).
    Invalid(Vec<Finding>),
    /// The file is well formed but in another version, or of an unknown kind.
    Unsupported {
        /// The compatible-version message.
        message: String,
    },
}

/// Reads one file: container rules, manifest, payload hash, kind
/// liturgy-import, version 2, payload contract and text hashes, then the
/// domain's [`validate_liturgy`]. Writes nothing anywhere.
pub fn read_liturgy_import(path: &Path, limits: &InspectLimits) -> LiturgyImportRead {
    answer(payload::from_path(path, limits, KIND, VERSION))
}

/// The bytes variant of [`read_liturgy_import`].
pub fn read_liturgy_import_bytes(bytes: &[u8], limits: &InspectLimits) -> LiturgyImportRead {
    answer(payload::from_bytes(bytes, limits, KIND, VERSION))
}

fn answer(payload: Result<Value, Refusal>) -> LiturgyImportRead {
    match payload.and_then(|value| decode_value(&value).map_err(Refusal::Invalid)) {
        Ok(document) => LiturgyImportRead::Valid(document),
        Err(Refusal::Invalid(findings)) => LiturgyImportRead::Invalid(findings),
        Err(Refusal::Unsupported(message)) => LiturgyImportRead::Unsupported { message },
    }
}

fn decode_value(value: &Value) -> Result<LiturgyDocument, Vec<Finding>> {
    let mut reader = Reader::default();
    let mut mismatches = Vec::new();
    let Some(document) = read_document(&mut reader, &mut mismatches, value) else {
        return Err(reader.findings);
    };
    if !reader.findings.is_empty() {
        return Err(reader.findings);
    }
    for problem in validate_liturgy(&document) {
        report(&mut mismatches, problem_finding(&problem));
    }
    if mismatches.is_empty() {
        Ok(document)
    } else {
        Err(mismatches)
    }
}

/// The document, as far as its shape allows. It is whole only when the reader
/// has no finding; `None` always comes with one.
fn read_document(
    reader: &mut Reader,
    mismatches: &mut Vec<Finding>,
    value: &Value,
) -> Option<LiturgyDocument> {
    let map = reader.document(value, VERSION)?;
    let members = [
        "schema_version",
        "id",
        "source",
        "celebration",
        "readings",
        "responses",
    ];
    reader.reject_unknown(map, &members, "");
    let id = identity(reader, map, "id", "");
    let source = reader.optional(map, "source", "", Pattern::Text);
    let celebration = member(reader, map, "celebration")
        .and_then(|value| read_celebration(reader, value, "/celebration"));
    let readings = entries(reader, map, "readings", |reader, value, pointer| {
        read_reading(reader, mismatches, value, pointer)
    });
    let responses = entries(reader, map, "responses", |reader, value, pointer| {
        read_response(reader, mismatches, value, pointer)
    });
    Some(LiturgyDocument {
        id: id?,
        source,
        celebration: celebration?,
        readings,
        responses,
    })
}

/// A required member of the root object, whatever it holds.
fn member<'a>(reader: &mut Reader, map: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    let value = map.get(key);
    if value.is_none() {
        reader.schema(&child("", key), "required field is missing");
    }
    value
}

/// A required list of the root object, each item read by `read`.
fn entries<T>(
    reader: &mut Reader,
    map: &Map<String, Value>,
    key: &str,
    mut read: impl FnMut(&mut Reader, &Value, &str) -> Option<T>,
) -> Vec<T> {
    let pointer = child("", key);
    let Some(value) = member(reader, map, key) else {
        return Vec::new();
    };
    let Some(items) = value.as_array() else {
        reader.schema(&pointer, "must be an array");
        return Vec::new();
    };
    items
        .iter()
        .enumerate()
        .filter_map(|(position, item)| read(reader, item, &at(&pointer, position)))
        .collect()
}

fn read_celebration(
    reader: &mut Reader,
    value: &Value,
    pointer: &str,
) -> Option<LiturgyCelebration> {
    let map = reader.object(value, pointer)?;
    reader.reject_unknown(map, &["id", "date", "title"], pointer);
    let id = identity(reader, map, "id", pointer);
    let title = reader.required(map, "title", pointer, Pattern::Text);
    let date = reader
        .required(map, "date", pointer, Pattern::Text)
        .and_then(|text| {
            let date = CivilDate::parse(&text).ok();
            if date.is_none() {
                reader.schema(
                    &child(pointer, "date"),
                    "must be a calendar date (YYYY-MM-DD)",
                );
            }
            date
        });
    Some(LiturgyCelebration {
        id: id?,
        date: date?,
        title: title?,
    })
}

/// The members a reading and a response share.
struct Common {
    id: EntityId,
    role: String,
    language: Option<EntryLanguage>,
    text: String,
}

fn read_common(
    reader: &mut Reader,
    mismatches: &mut Vec<Finding>,
    map: &Map<String, Value>,
    pointer: &str,
) -> Option<Common> {
    let id = identity(reader, map, "id", pointer);
    let role = reader.required(map, "role", pointer, Pattern::Text);
    let language = reader.optional(map, "language", pointer, Pattern::Text);
    let text = reader.required(map, "text", pointer, Pattern::Text);
    let recorded = reader.required(map, "text_sha256", pointer, Pattern::Sha256);
    let (text, recorded) = (text?, recorded?);
    let computed = sha256_hex(text.as_bytes());
    if computed != recorded {
        report(
            mismatches,
            Finding::new(
                FindingCode::HashMismatch,
                child(pointer, "text_sha256"),
                format!("recorded {recorded}, recomputed {computed}"),
            ),
        );
    }
    Some(Common {
        id: id?,
        role: role?,
        language: language.map(EntryLanguage::named),
        text,
    })
}

fn read_reading(
    reader: &mut Reader,
    mismatches: &mut Vec<Finding>,
    value: &Value,
    pointer: &str,
) -> Option<ImportReading> {
    let map = reader.object(value, pointer)?;
    let members = [
        "id",
        "role",
        "language",
        "citation",
        "title",
        "text",
        "text_sha256",
    ];
    reader.reject_unknown(map, &members, pointer);
    let citation = reader.optional(map, "citation", pointer, Pattern::Text);
    let title = reader.optional(map, "title", pointer, Pattern::Text);
    let common = read_common(reader, mismatches, map, pointer)?;
    Some(ImportReading {
        id: common.id,
        role: Named::<ReadingRole>::from_name(common.role),
        language: common.language,
        citation,
        title,
        text: PrivateText::from(common.text),
    })
}

fn read_response(
    reader: &mut Reader,
    mismatches: &mut Vec<Finding>,
    value: &Value,
    pointer: &str,
) -> Option<ImportResponse> {
    let map = reader.object(value, pointer)?;
    let members = [
        "id",
        "role",
        "language",
        "follows",
        "prompt_speaker",
        "prompt",
        "speaker",
        "text",
        "text_sha256",
    ];
    reader.reject_unknown(map, &members, pointer);
    let follows = if map.contains_key("follows") {
        identity(reader, map, "follows", pointer)
    } else {
        None
    };
    let prompt_speaker = reader.optional(map, "prompt_speaker", pointer, Pattern::Text);
    let prompt = reader.optional(map, "prompt", pointer, Pattern::Text);
    let speaker = reader.optional(map, "speaker", pointer, Pattern::Text);
    let common = read_common(reader, mismatches, map, pointer)?;
    Some(ImportResponse {
        id: common.id,
        role: Named::<ResponsePlace>::from_name(common.role),
        language: common.language,
        follows,
        prompt_speaker: prompt_speaker.map(Named::<PromptSpeaker>::from_name),
        prompt: prompt.map(PrivateText::from),
        speaker: speaker.map(Named::<ResponseSpeaker>::from_name),
        text: common.text,
    })
}

/// A required identity, or a finding.
fn identity(
    reader: &mut Reader,
    map: &Map<String, Value>,
    key: &str,
    pointer: &str,
) -> Option<EntityId> {
    let text = reader.required(map, key, pointer, Pattern::Uuid)?;
    let id = EntityId::parse(&text).ok();
    if id.is_none() {
        reader.schema(&child(pointer, key), "must be a lowercase UUIDv4");
    }
    id
}

fn problem_finding(problem: &LiturgyProblem) -> Finding {
    let code = match problem {
        LiturgyProblem::UnknownReading { .. } => FindingCode::MissingReference,
        LiturgyProblem::NoReading | LiturgyProblem::DuplicateId { .. } => FindingCode::Schema,
    };
    Finding::new(code, problem.pointer(), problem.to_string())
}
