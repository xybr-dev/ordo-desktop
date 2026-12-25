//! What the readers of every payload contract share: a file or its bytes to
//! verified JSON, and the shape checks of one JSON object.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Map, Value};

use super::container::{InspectLimits, Opened, Refusal, is_sha256, is_uuid_v4, open};
use super::findings::{Finding, FindingCode, report};
use super::strict_json;

/// The payload of the file at `path`, which must be of `kind` at `version`.
/// Reads the archive into memory and writes nothing.
pub(super) fn from_path(
    path: &Path,
    limits: &InspectLimits,
    kind: &str,
    version: u64,
) -> Result<Value, Refusal> {
    let size = std::fs::metadata(path).map_err(unreadable)?.len();
    if size > limits.max_archive {
        return Err(Finding::container(format!(
            "The file is {size} bytes; the limit is {} bytes.",
            limits.max_archive
        ))
        .into());
    }
    let bytes = std::fs::read(path).map_err(unreadable)?;
    from_bytes(&bytes, limits, kind, version)
}

fn unreadable(error: std::io::Error) -> Finding {
    Finding::new(
        FindingCode::Unreadable,
        "",
        format!("The file could not be read: {error}"),
    )
}

/// The bytes variant of [`from_path`].
pub(super) fn from_bytes(
    bytes: &[u8],
    limits: &InspectLimits,
    kind: &str,
    version: u64,
) -> Result<Value, Refusal> {
    let Opened { payload } = open(bytes, limits, kind, version)?;
    strict_json::parse(&payload).map_err(|error| {
        let message = if error.is_data() {
            format!("payload.json: {error}")
        } else {
            format!("payload.json is not valid JSON: {error}")
        };
        Finding::new(FindingCode::Schema, "", message).into()
    })
}

/// The rule a string member obeys.
#[derive(Clone, Copy)]
pub(super) enum Pattern {
    Uuid,
    Text,
    Line,
    Sha256,
}

/// Walks one payload, collecting every shape problem with its JSON Pointer.
#[derive(Default)]
pub(super) struct Reader {
    pub(super) findings: Vec<Finding>,
    ids: BTreeSet<String>,
}

/// The pointer of member `key` of the object at `pointer`.
pub(super) fn child(pointer: &str, key: &str) -> String {
    format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1"))
}

/// The pointer of one item of the array at `pointer`.
pub(super) fn at(pointer: &str, position: usize) -> String {
    format!("{pointer}/{position}")
}

impl Reader {
    /// The payload's root object, once it says it is contract `version`.
    pub(super) fn document<'a>(
        &mut self,
        value: &'a Value,
        version: u64,
    ) -> Option<&'a Map<String, Value>> {
        let map = self.object(value, "")?;
        let Some(found) = map.get("schema_version") else {
            self.schema("/schema_version", "required field is missing");
            return None;
        };
        match found.as_u64() {
            Some(found) if found == version => return Some(map),
            Some(found) => self.findings.push(Finding::new(
                FindingCode::UnsupportedVersion,
                "/schema_version",
                format!("schema_version {found} is not supported by this build (v{version})"),
            )),
            None => self.schema("/schema_version", "must be an integer"),
        }
        None
    }

    pub(super) fn schema(&mut self, pointer: &str, message: impl Into<String>) {
        report(
            &mut self.findings,
            Finding::new(FindingCode::Schema, pointer, message),
        );
    }

    pub(super) fn object<'a>(
        &mut self,
        value: &'a Value,
        pointer: &str,
    ) -> Option<&'a Map<String, Value>> {
        let map = value.as_object();
        if map.is_none() {
            self.schema(pointer, "must be a JSON object");
        }
        map
    }

    pub(super) fn reject_unknown(
        &mut self,
        map: &Map<String, Value>,
        allowed: &[&str],
        pointer: &str,
    ) {
        for key in map.keys() {
            if !allowed.contains(&key.as_str()) {
                self.schema(&child(pointer, key), "unknown field");
            }
        }
    }

    /// A string at `pointer` matching `pattern`, or a finding.
    pub(super) fn string(
        &mut self,
        value: &Value,
        pointer: &str,
        pattern: Pattern,
    ) -> Option<String> {
        let Some(text) = value.as_str() else {
            self.schema(pointer, "must be a string");
            return None;
        };
        let (valid, rule) = match pattern {
            Pattern::Uuid => (is_uuid_v4(text), "must be a lowercase UUIDv4"),
            Pattern::Text => (
                text.chars().any(|c| !c.is_whitespace()),
                "must contain a non-whitespace character",
            ),
            Pattern::Line => (
                !text.contains(['\r', '\n']) && text.chars().any(|c| !c.is_whitespace()),
                "must be one non-blank line without a line break",
            ),
            Pattern::Sha256 => (is_sha256(text), "must be a lowercase hex SHA-256"),
        };
        if !valid {
            self.schema(pointer, rule);
            return None;
        }
        Some(text.to_owned())
    }

    pub(super) fn required(
        &mut self,
        map: &Map<String, Value>,
        key: &str,
        pointer: &str,
        pattern: Pattern,
    ) -> Option<String> {
        let here = child(pointer, key);
        match map.get(key) {
            Some(value) => self.string(value, &here, pattern),
            None => {
                self.schema(&here, "required field is missing");
                None
            }
        }
    }

    pub(super) fn optional(
        &mut self,
        map: &Map<String, Value>,
        key: &str,
        pointer: &str,
        pattern: Pattern,
    ) -> Option<String> {
        let value = map.get(key)?;
        self.string(value, &child(pointer, key), pattern)
    }

    /// A list of strings; `min` is its least length.
    pub(super) fn list(
        &mut self,
        map: &Map<String, Value>,
        key: &str,
        pointer: &str,
        pattern: Pattern,
        min: usize,
    ) -> Vec<String> {
        let here = child(pointer, key);
        let Some(value) = map.get(key) else {
            if min > 0 {
                self.schema(&here, "required field is missing");
            }
            return Vec::new();
        };
        let Some(items) = value.as_array() else {
            self.schema(&here, "must be an array");
            return Vec::new();
        };
        if items.len() < min {
            self.schema(&here, format!("must contain at least {min} item(s)"));
        }
        items
            .iter()
            .enumerate()
            .filter_map(|(position, item)| self.string(item, &at(&here, position), pattern))
            .collect()
    }

    /// An id that must also be new to the document.
    pub(super) fn unique_id(&mut self, id: Option<String>, pointer: &str) -> Option<String> {
        let id = id?;
        if !self.ids.insert(id.clone()) {
            self.schema(pointer, format!("duplicate id {id}"));
        }
        Some(id)
    }
}
