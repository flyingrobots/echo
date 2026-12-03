// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The retained Ambyte bounded-read package is pinned by full identity.
//!
//! The fixture directory `fixtures/ambyte-node-atom-read/` holds the package
//! bytes, their SHA-256 and an evidence manifest. These tests recompute the
//! digests of the bytes and of the hex file, and refuse a manifest that
//! abbreviates an identity, leaves an evidence number without one of the five
//! labels, or drops a required section. With feature `trusted_runtime` they
//! also rerun the standalone evaluator over every recorded row and compare
//! each actual counter with the manifest.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
};
use sha2::{Digest, Sha256};

const SPECIFICATION: &str =
    "https://github.com/flyingrobots/amblicit/blob/3ea0f74d/docs/SPEC_ambyte-core-semantics-v0.md";
const PRICING_DECISION: &str = "https://github.com/flyingrobots/amblicit/blob/3ea0f74d/docs/design/ambyte-w9-read-pricing-decision.md";

/// The labels of the one-admission-path design's G0 exit criterion.
const LABELS: [&str; 4] = [
    "actual counter",
    "actual dependency",
    "declared ceiling",
    "compiler bound",
];

/// A JSON value with object fields kept in document order. `serde_json` is
/// banned in warp-core, so the manifest is read by this small parser, which
/// accepts only the subset the manifest uses: no fractions, exponents, signs
/// or `\u` escapes, and no duplicate keys.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Json {
    Null,
    Bool(bool),
    Number(u64),
    Text(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn parse(text: &str) -> Result<Json, String> {
        let mut parser = Parser {
            bytes: text.as_bytes(),
            at: 0,
        };
        let value = parser.value()?;
        parser.space();
        if parser.at == parser.bytes.len() {
            Ok(value)
        } else {
            Err(format!("trailing input at byte {}", parser.at))
        }
    }

    fn space(&mut self) {
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, expected: u8) -> Result<(), String> {
        self.space();
        if self.bytes.get(self.at) == Some(&expected) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!(
                "expected {:?} at byte {}",
                char::from(expected),
                self.at
            ))
        }
    }

    fn keyword(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(format!("unknown token at byte {}", self.at))
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.space();
        match self.bytes.get(self.at) {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.text().map(Json::Text),
            Some(b't') => self.keyword("true", Json::Bool(true)),
            Some(b'f') => self.keyword("false", Json::Bool(false)),
            Some(b'n') => self.keyword("null", Json::Null),
            Some(byte) if byte.is_ascii_digit() => self.number(),
            _ => Err(format!("unsupported value at byte {}", self.at)),
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.at;
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        let digits = std::str::from_utf8(&self.bytes[start..self.at]).unwrap();
        if digits.len() > 1 && digits.starts_with('0') {
            return Err(format!("leading zero at byte {start}"));
        }
        if matches!(self.bytes.get(self.at), Some(b'.' | b'e' | b'E')) {
            return Err(format!("non-integer number at byte {start}"));
        }
        digits
            .parse()
            .map(Json::Number)
            .map_err(|error| format!("number at byte {start}: {error}"))
    }

    fn text(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out = Vec::new();
        loop {
            let byte = *self
                .bytes
                .get(self.at)
                .ok_or_else(|| "unterminated string".to_owned())?;
            self.at += 1;
            match byte {
                b'"' => return String::from_utf8(out).map_err(|error| error.to_string()),
                b'\\' => {
                    let escaped = self.bytes.get(self.at).copied();
                    self.at += 1;
                    match escaped {
                        Some(b'"') => out.push(b'"'),
                        Some(b'\\') => out.push(b'\\'),
                        Some(b'/') => out.push(b'/'),
                        _ => return Err(format!("unsupported escape at byte {}", self.at - 1)),
                    }
                }
                byte if byte < 0x20 => {
                    return Err(format!("control byte in string at byte {}", self.at - 1))
                }
                byte => out.push(byte),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.eat(b'[')?;
        let mut items = Vec::new();
        self.space();
        if self.bytes.get(self.at) == Some(&b']') {
            self.at += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.space();
            match self.bytes.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.at)),
            }
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.eat(b'{')?;
        let mut fields: Vec<(String, Json)> = Vec::new();
        self.space();
        if self.bytes.get(self.at) == Some(&b'}') {
            self.at += 1;
            return Ok(Json::Object(fields));
        }
        loop {
            self.space();
            let key = self.text()?;
            if fields.iter().any(|(existing, _)| existing == &key) {
                return Err(format!("duplicate key {key:?}"));
            }
            self.eat(b':')?;
            let value = self.value()?;
            fields.push((key, value));
            self.space();
            match self.bytes.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Json::Object(fields));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.at)),
            }
        }
    }
}

impl Json {
    fn field(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// The value at a `/`-separated path of object keys.
    /// The value at a `/`-separated path of object keys and array indices.
    fn at(&self, path: &str) -> Option<&Json> {
        path.split('/')
            .skip(1)
            .try_fold(self, |value, key| match value {
                Json::Array(items) => key.parse::<usize>().ok().and_then(|i| items.get(i)),
                _ => value.field(key),
            })
    }

    fn at_mut(&mut self, path: &str) -> &mut Json {
        path.split('/')
            .skip(1)
            .fold(self, |value, key| match value {
                Json::Array(items) => key
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| items.get_mut(index))
                    .unwrap_or_else(|| panic!("{path} is missing")),
                Json::Object(fields) => {
                    &mut fields
                        .iter_mut()
                        .find(|(name, _)| name == key)
                        .unwrap_or_else(|| panic!("{path} is missing"))
                        .1
                }
                _ => panic!("{path} crosses a scalar"),
            })
    }

    /// Removes the field at the end of `path`, which must exist.
    fn remove(&mut self, path: &str) {
        let (parent, key) = path.rsplit_once('/').unwrap();
        let Json::Object(fields) = self.at_mut(parent) else {
            panic!("{parent} is not an object");
        };
        let before = fields.len();
        fields.retain(|(name, _)| name != key);
        assert_eq!(fields.len() + 1, before, "{path} is missing");
    }

    fn as_text(&self) -> Option<&str> {
        match self {
            Json::Text(text) => Some(text),
            _ => None,
        }
    }
}

const MANIFEST: &str = include_str!("fixtures/ambyte-node-atom-read/MANIFEST.json");
const PACKAGE_HEX: &str =
    include_str!("fixtures/ambyte-node-atom-read/executable-operation-package.hex");
const PACKAGE_SHA256: &str =
    include_str!("fixtures/ambyte-node-atom-read/executable-operation-package.sha256");

fn manifest() -> Json {
    Parser::parse(MANIFEST).expect("MANIFEST.json is JSON")
}

fn text<'a>(value: &'a Json, path: &str) -> &'a str {
    value
        .at(path)
        .and_then(Json::as_text)
        .unwrap_or_else(|| panic!("manifest field {path} is missing or not text"))
}

fn is_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The paths of the only numbers that are not evidence, so carry no label:
/// the package byte length (an identity, checked against the bytes), site
/// identifiers, and the inputs of the standalone runs. A `*` matches one
/// array index or object key.
const STRUCTURAL_NUMBERS: [&str; 5] = [
    "/package/byte_length",
    "/event_inventory/charged_sites/*/site",
    "/provenance/echo_measurement/host_limits/*",
    "/raw_outputs/echo_standalone_evaluator/success/*/payload_bytes",
    "/raw_outputs/echo_standalone_evaluator/failures/*/payload_bytes",
];

fn is_structural(path: &str) -> bool {
    STRUCTURAL_NUMBERS.iter().any(|pattern| {
        let (mut want, mut have) = (pattern.split('/'), path.split('/'));
        loop {
            match (want.next(), have.next()) {
                (None, None) => return true,
                (Some("*"), Some(_)) => {}
                (Some(want), Some(have)) if want == have => {}
                _ => return false,
            }
        }
    })
}

/// What a required manifest field must hold.
#[derive(Clone, Copy)]
enum Shape {
    Text,
    Number,
    Object,
    Array,
}

/// The manifest's schema discriminator.
const SCHEMA: &str = "echo.ambyte-node-atom-read-manifest/v1";

/// Every field of the manifest, with its shape. Text, objects and arrays must
/// be non-empty. A `*` stands for every element of an array, and each element
/// must have the fields that follow it. The one field not listed is a failure
/// row's payload, which is either `payload` (text) or `payload_bytes` (a
/// number); `check` requires exactly one.
const REQUIRED: [(&str, Shape); 159] = [
    ("/schema", Shape::Text),
    ("/about", Shape::Text),
    ("/package", Shape::Object),
    ("/package/file", Shape::Text),
    ("/package/encoding", Shape::Text),
    ("/package/byte_length", Shape::Number),
    ("/package/sha256", Shape::Text),
    ("/package/sha256_file", Shape::Text),
    ("/package/operation_package_digest", Shape::Object),
    ("/package/operation_package_digest/domain", Shape::Text),
    ("/package/operation_package_digest/digest", Shape::Text),
    ("/package/hex_file", Shape::Object),
    ("/package/hex_file/sha256", Shape::Text),
    ("/package/copied_from", Shape::Text),
    ("/provenance", Shape::Object),
    ("/provenance/compiler", Shape::Object),
    ("/provenance/compiler/repository", Shape::Text),
    ("/provenance/compiler/commit", Shape::Text),
    ("/provenance/compiler/role", Shape::Text),
    ("/provenance/compiler/package_generation", Shape::Text),
    ("/provenance/echo_publication", Shape::Object),
    ("/provenance/echo_publication/repository", Shape::Text),
    ("/provenance/echo_publication/commit", Shape::Text),
    ("/provenance/echo_publication/role", Shape::Text),
    ("/provenance/echo_measurement", Shape::Object),
    ("/provenance/echo_measurement/repository", Shape::Text),
    ("/provenance/echo_measurement/commit", Shape::Text),
    ("/provenance/echo_measurement/role", Shape::Text),
    ("/provenance/echo_measurement/reproduced_by", Shape::Text),
    ("/provenance/echo_measurement/evaluator", Shape::Text),
    ("/provenance/echo_measurement/features", Shape::Array),
    ("/provenance/echo_measurement/features/*", Shape::Text),
    ("/provenance/echo_measurement/host_limits", Shape::Object),
    (
        "/provenance/echo_measurement/host_limits/max_package_bytes",
        Shape::Number,
    ),
    (
        "/provenance/echo_measurement/host_limits/max_input_bytes",
        Shape::Number,
    ),
    (
        "/provenance/echo_measurement/host_limits/max_steps",
        Shape::Number,
    ),
    (
        "/provenance/echo_measurement/host_limits/max_allocated_bytes",
        Shape::Number,
    ),
    (
        "/provenance/echo_measurement/host_limits/max_output_bytes",
        Shape::Number,
    ),
    (
        "/provenance/echo_measurement/host_limits/max_reads",
        Shape::Number,
    ),
    (
        "/provenance/echo_measurement/host_limits/max_read_bytes",
        Shape::Number,
    ),
    ("/provenance/echo_measurement/store", Shape::Text),
    ("/provenance/oracle", Shape::Object),
    ("/provenance/oracle/repository", Shape::Text),
    ("/provenance/oracle/commit", Shape::Text),
    ("/provenance/oracle/crate", Shape::Text),
    ("/provenance/oracle/readme_section", Shape::Text),
    ("/provenance/translator", Shape::Object),
    ("/provenance/translator/name", Shape::Text),
    ("/provenance/translator/version", Shape::Text),
    ("/provenance/translator/oracle_profile", Shape::Object),
    (
        "/provenance/translator/oracle_profile/ambyte-oracle-ir",
        Shape::Text,
    ),
    (
        "/provenance/translator/oracle_profile/ambyte-oracle-primitives",
        Shape::Text,
    ),
    (
        "/provenance/translator/oracle_profile/ambyte-oracle-observation",
        Shape::Text,
    ),
    ("/links", Shape::Object),
    ("/links/specification", Shape::Text),
    ("/links/pricing_decision", Shape::Text),
    ("/artifact_versions", Shape::Object),
    ("/artifact_versions/package", Shape::Text),
    ("/artifact_versions/kind", Shape::Text),
    ("/artifact_versions/core", Shape::Text),
    ("/artifact_versions/target_ir", Shape::Text),
    ("/artifact_versions/read_intrinsic", Shape::Text),
    ("/operation", Shape::Text),
    ("/event_inventory", Shape::Object),
    ("/event_inventory/charged_sites", Shape::Array),
    ("/event_inventory/charged_sites/*", Shape::Object),
    ("/event_inventory/charged_sites/*/site", Shape::Number),
    ("/event_inventory/charged_sites/*/artifact_id", Shape::Text),
    ("/event_inventory/charged_sites/*/event", Shape::Text),
    ("/event_inventory/uncharged_constructs", Shape::Array),
    ("/event_inventory/uncharged_constructs/*", Shape::Text),
    ("/event_inventory/authored_failures", Shape::Object),
    ("/event_inventory/authored_failures/missing", Shape::Text),
    ("/event_inventory/authored_failures/not_atom", Shape::Text),
    (
        "/event_inventory/authored_failures/type_mismatch",
        Shape::Text,
    ),
    ("/event_inventory/authored_failures/too_large", Shape::Text),
    ("/event_inventory/authored_failures/guard", Shape::Text),
    ("/declared_ceilings", Shape::Object),
    ("/declared_ceilings/read_max_bytes", Shape::Object),
    ("/declared_ceilings/read_max_bytes/value", Shape::Number),
    ("/declared_ceilings/read_max_bytes/label", Shape::Text),
    ("/declared_ceilings/read_max_bytes/source", Shape::Text),
    ("/declared_ceilings/max_steps", Shape::Object),
    ("/declared_ceilings/max_steps/value", Shape::Number),
    ("/declared_ceilings/max_steps/label", Shape::Text),
    ("/declared_ceilings/max_steps/source", Shape::Text),
    ("/declared_ceilings/max_allocated_bytes", Shape::Object),
    (
        "/declared_ceilings/max_allocated_bytes/value",
        Shape::Number,
    ),
    ("/declared_ceilings/max_allocated_bytes/label", Shape::Text),
    ("/declared_ceilings/max_allocated_bytes/source", Shape::Text),
    ("/declared_ceilings/max_output_bytes", Shape::Object),
    ("/declared_ceilings/max_output_bytes/value", Shape::Number),
    ("/declared_ceilings/max_output_bytes/label", Shape::Text),
    ("/declared_ceilings/max_output_bytes/source", Shape::Text),
    ("/declared_ceilings/max_reads", Shape::Object),
    ("/declared_ceilings/max_reads/value", Shape::Number),
    ("/declared_ceilings/max_reads/label", Shape::Text),
    ("/declared_ceilings/max_reads/source", Shape::Text),
    ("/declared_ceilings/max_read_bytes", Shape::Object),
    ("/declared_ceilings/max_read_bytes/value", Shape::Number),
    ("/declared_ceilings/max_read_bytes/label", Shape::Text),
    ("/declared_ceilings/max_read_bytes/source", Shape::Text),
    ("/compiler_bound", Shape::Object),
    ("/compiler_bound/value", Shape::Number),
    ("/compiler_bound/label", Shape::Text),
    ("/compiler_bound/tariff", Shape::Text),
    ("/compiler_bound/source", Shape::Text),
    ("/raw_outputs", Shape::Object),
    ("/raw_outputs/echo_standalone_evaluator", Shape::Object),
    ("/raw_outputs/echo_standalone_evaluator/note", Shape::Text),
    (
        "/raw_outputs/echo_standalone_evaluator/success",
        Shape::Array,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*",
        Shape::Object,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/payload_bytes",
        Shape::Number,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/steps",
        Shape::Object,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/steps/value",
        Shape::Number,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/steps/label",
        Shape::Text,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/allocated_bytes",
        Shape::Object,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/allocated_bytes/value",
        Shape::Number,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/allocated_bytes/label",
        Shape::Text,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/reads",
        Shape::Object,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/reads/value",
        Shape::Number,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/reads/label",
        Shape::Text,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/read_bytes",
        Shape::Object,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/read_bytes/value",
        Shape::Number,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/success/*/read_bytes/label",
        Shape::Text,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures",
        Shape::Array,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*",
        Shape::Object,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/case",
        Shape::Text,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/node",
        Shape::Text,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/read_type",
        Shape::Text,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/expected",
        Shape::Text,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/coordinate",
        Shape::Text,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/cause",
        Shape::Text,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/least_max_steps",
        Shape::Object,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/least_max_steps/value",
        Shape::Number,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/least_max_steps/label",
        Shape::Text,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/least_max_allocated_bytes",
        Shape::Object,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/least_max_allocated_bytes/value",
        Shape::Number,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures/*/least_max_allocated_bytes/label",
        Shape::Text,
    ),
    ("/raw_outputs/oracle_translated_plan", Shape::Object),
    ("/raw_outputs/oracle_translated_plan/note", Shape::Text),
    (
        "/raw_outputs/oracle_translated_plan/five_byte_read",
        Shape::Object,
    ),
    (
        "/raw_outputs/oracle_translated_plan/five_byte_read/outcome",
        Shape::Text,
    ),
    (
        "/raw_outputs/oracle_translated_plan/five_byte_read/charge",
        Shape::Object,
    ),
    (
        "/raw_outputs/oracle_translated_plan/five_byte_read/charge/value",
        Shape::Number,
    ),
    (
        "/raw_outputs/oracle_translated_plan/five_byte_read/charge/label",
        Shape::Text,
    ),
    (
        "/raw_outputs/oracle_translated_plan/five_byte_read/charge/derivation",
        Shape::Text,
    ),
    (
        "/raw_outputs/oracle_translated_plan/five_byte_read/dependency",
        Shape::Object,
    ),
    (
        "/raw_outputs/oracle_translated_plan/five_byte_read/dependency/value",
        Shape::Text,
    ),
    (
        "/raw_outputs/oracle_translated_plan/five_byte_read/dependency/label",
        Shape::Text,
    ),
    (
        "/raw_outputs/oracle_translated_plan/absent_atom",
        Shape::Object,
    ),
    (
        "/raw_outputs/oracle_translated_plan/absent_atom/outcome",
        Shape::Text,
    ),
    (
        "/raw_outputs/oracle_translated_plan/absent_atom/charge",
        Shape::Object,
    ),
    (
        "/raw_outputs/oracle_translated_plan/absent_atom/charge/value",
        Shape::Number,
    ),
    (
        "/raw_outputs/oracle_translated_plan/absent_atom/charge/label",
        Shape::Text,
    ),
    (
        "/raw_outputs/oracle_translated_plan/absent_atom/charge/derivation",
        Shape::Text,
    ),
    (
        "/raw_outputs/oracle_translated_plan/absent_atom/dependency",
        Shape::Object,
    ),
    (
        "/raw_outputs/oracle_translated_plan/absent_atom/dependency/value",
        Shape::Text,
    ),
    (
        "/raw_outputs/oracle_translated_plan/absent_atom/dependency/label",
        Shape::Text,
    ),
];

/// The concrete paths a `REQUIRED` pattern names, each with its value if present.
fn expand<'a>(
    value: Option<&'a Json>,
    path: String,
    rest: &[&str],
    out: &mut Vec<(String, Option<&'a Json>)>,
) {
    let Some((&key, rest)) = rest.split_first() else {
        out.push((path, value));
        return;
    };
    match (key, value) {
        ("*", Some(Json::Array(items))) => {
            for (index, item) in items.iter().enumerate() {
                expand(Some(item), format!("{path}/{index}"), rest, out);
            }
        }
        ("*", _) => out.push((path, None)),
        (key, value) => expand(
            value.and_then(|value| value.field(key)),
            format!("{path}/{key}"),
            rest,
            out,
        ),
    }
}

/// Refuses a manifest whose identities are abbreviated, whose evidence is
/// unlabelled, or whose required sections are missing, null or empty. A field
/// named `commit` must hold 40 lowercase hexadecimal characters; `sha256` and
/// `digest` must hold 64. Every object carrying a `value` must carry one of
/// the five labels, and every other number must sit at a path in
/// [`STRUCTURAL_NUMBERS`]. The compiler bound must be recorded with its value
/// and tariff, and no `U_reference` may appear (issue #1052: the package
/// carries `U`).
fn check(manifest: &Json) -> Result<(), String> {
    fn walk(path: &str, value: &Json) -> Result<(), String> {
        match value {
            Json::Object(fields) => {
                let labelled = value.field("value").is_some();
                if labelled {
                    let label = value.field("label").and_then(Json::as_text);
                    if !label.is_some_and(|label| LABELS.contains(&label)) {
                        return Err(format!("{path} has value but label {label:?}"));
                    }
                }
                for (key, field) in fields {
                    let at = format!("{path}/{key}");
                    let length = match key.as_str() {
                        "commit" => Some(40),
                        "sha256" | "digest" => Some(64),
                        _ => None,
                    };
                    if let Some(length) = length {
                        let full = field.as_text().is_some_and(|text| is_hex(text, length));
                        if !full {
                            return Err(format!("{at} is not {length} lowercase hex: {field:?}"));
                        }
                    }
                    if labelled && key == "value" && matches!(field, Json::Number(_)) {
                        continue;
                    }
                    walk(&at, field)?;
                }
                Ok(())
            }
            Json::Array(items) => items
                .iter()
                .enumerate()
                .try_for_each(|(index, item)| walk(&format!("{path}/{index}"), item)),
            Json::Number(_) if !is_structural(path) => Err(format!("{path} is a bare number")),
            _ => Ok(()),
        }
    }
    if manifest.at("/schema").and_then(Json::as_text) != Some(SCHEMA) {
        return Err(format!("/schema is not {SCHEMA}"));
    }
    walk("", manifest)?;
    for (pattern, shape) in REQUIRED {
        let segments: Vec<&str> = pattern.split('/').skip(1).collect();
        let mut found = Vec::new();
        expand(Some(manifest), String::new(), &segments, &mut found);
        for (path, field) in found {
            let (fits, wanted) = match shape {
                Shape::Text => (
                    field
                        .and_then(Json::as_text)
                        .is_some_and(|text| !text.is_empty()),
                    "non-empty text",
                ),
                Shape::Number => (matches!(field, Some(Json::Number(_))), "a number"),
                Shape::Object => (
                    matches!(field, Some(Json::Object(fields)) if !fields.is_empty()),
                    "a non-empty object",
                ),
                Shape::Array => (
                    matches!(field, Some(Json::Array(items)) if !items.is_empty()),
                    "a non-empty array",
                ),
            };
            if !fits {
                return Err(format!("{path} is not {wanted}"));
            }
        }
    }
    if let Some(Json::Array(rows)) = manifest.at("/raw_outputs/echo_standalone_evaluator/failures")
    {
        for (index, row) in rows.iter().enumerate() {
            let payload = match (row.field("payload"), row.field("payload_bytes")) {
                (Some(Json::Text(text)), None) => !text.is_empty(),
                (None, Some(Json::Number(_))) => true,
                _ => false,
            };
            if !payload {
                return Err(format!(
                    "/raw_outputs/echo_standalone_evaluator/failures/{index} needs exactly one of payload (text) and payload_bytes (a number)"
                ));
            }
        }
    }
    let recorded = manifest.at("/compiler_bound/label")
        == Some(&Json::Text("compiler bound".into()))
        && matches!(manifest.at("/compiler_bound/value"), Some(Json::Number(_)))
        && manifest.at("/compiler_bound/tariff") == Some(&Json::Text("ambyte-tariff/2".into()));
    if !recorded {
        return Err(
            "/compiler_bound must be labelled compiler bound, with a value in ambyte-tariff/2"
                .to_owned(),
        );
    }
    if manifest.at("/reference").is_some() {
        return Err("/reference: the manifest records no U_reference".to_owned());
    }
    Ok(())
}

#[test]
fn package_bytes_hash_to_the_manifest_pins() {
    let manifest = manifest();
    // The files are included at compile time, so the manifest must name exactly these two.
    assert_eq!(
        text(&manifest, "/package/file"),
        "executable-operation-package.hex",
        "package file name"
    );
    assert_eq!(
        text(&manifest, "/package/sha256_file"),
        "executable-operation-package.sha256",
        "retained SHA-256 file name"
    );
    // The manifest's encoding: lowercase hexadecimal and one trailing newline.
    let body = PACKAGE_HEX
        .strip_suffix('\n')
        .expect("the package file ends in a newline");
    assert!(
        is_hex(body, body.len()) && body.len().is_multiple_of(2),
        "the package file is lowercase hexadecimal with exactly one trailing newline"
    );
    assert_eq!(
        hex::encode(Sha256::digest(PACKAGE_HEX.as_bytes())),
        text(&manifest, "/package/hex_file/sha256"),
        "SHA-256 of the hex file"
    );
    let bytes = hex::decode(body).expect("the package file is hexadecimal");
    let sha256 = hex::encode(Sha256::digest(&bytes));
    assert_eq!(
        Some(&Json::Number(u64::try_from(bytes.len()).unwrap())),
        manifest.at("/package/byte_length"),
        "package byte length"
    );
    assert_eq!(
        sha256,
        text(&manifest, "/package/sha256"),
        "package SHA-256"
    );
    assert_eq!(PACKAGE_SHA256.trim(), sha256, "retained SHA-256 file");
    assert_eq!(
        text(&manifest, "/package/operation_package_digest/domain"),
        "echo.operation-package/v1"
    );
    let value = decode(&bytes).expect("the package is canonical CBOR");
    assert_eq!(
        hex::encode(digest("echo.operation-package/v1", &value).unwrap()),
        text(&manifest, "/package/operation_package_digest/digest"),
        "domain-framed package digest"
    );
    // The compiler bound is the package's `semantic_bound` (C008 "In the
    // package"); C008 Table 54 gives U = (5 + 1 * 1,048,576) + 2 + 1.
    let echo_edict_canonical::CanonicalValueV1::Map(fields) = &value else {
        panic!("package map")
    };
    let bound = &fields
        .iter()
        .find(|(key, _)| {
            key == &echo_edict_canonical::CanonicalValueV1::Text("semantic_bound".into())
        })
        .expect("the package carries semantic_bound")
        .1;
    assert_eq!(
        bound,
        &echo_edict_canonical::CanonicalValueV1::Map(vec![
            (
                echo_edict_canonical::CanonicalValueV1::Text("units".into()),
                echo_edict_canonical::CanonicalValueV1::Integer(1_048_584)
            ),
            (
                echo_edict_canonical::CanonicalValueV1::Text("tariff".into()),
                echo_edict_canonical::CanonicalValueV1::Text("ambyte-tariff/2".into())
            ),
        ])
    );
    assert_eq!(
        manifest.at("/compiler_bound/value"),
        Some(&Json::Number(1_048_584)),
        "compiler bound"
    );
}

#[test]
fn manifest_names_every_identity_in_full_and_labels_every_number() {
    assert_eq!(check(&manifest()), Ok(()));
}

#[test]
fn schema_check_refuses_an_abbreviated_commit() {
    let mut abbreviated = manifest();
    *abbreviated.at_mut("/provenance/compiler/commit") = Json::Text("2405a550".into());
    assert_eq!(
        check(&abbreviated),
        Err("/provenance/compiler/commit is not 40 lowercase hex: Text(\"2405a550\")".to_owned())
    );
}

#[test]
fn schema_check_refuses_an_unlabelled_number() {
    let mut unlabelled = manifest();
    *unlabelled.at_mut("/compiler_bound/label") = Json::Text("tariff".into());
    assert_eq!(
        check(&unlabelled),
        Err("/compiler_bound has value but label Some(\"tariff\")".to_owned())
    );
}

#[test]
fn manifest_links_the_specification_and_the_pricing_decision() {
    let manifest = manifest();
    assert_eq!(text(&manifest, "/links/specification"), SPECIFICATION);
    assert_eq!(text(&manifest, "/links/pricing_decision"), PRICING_DECISION);
}

#[test]
fn schema_check_refuses_a_bare_measurement() {
    let mut bare = manifest();
    let path = "/raw_outputs/echo_standalone_evaluator/success/0/steps";
    *bare.at_mut(path) = Json::Number(67);
    assert_eq!(check(&bare), Err(format!("{path} is a bare number")));
}

#[test]
fn schema_check_refuses_a_value_without_a_label() {
    let mut unlabelled = manifest();
    unlabelled.remove("/compiler_bound/label");
    assert_eq!(
        check(&unlabelled),
        Err("/compiler_bound has value but label None".to_owned())
    );
}

#[test]
fn schema_check_refuses_null_empty_or_missing_evidence_sections() {
    for (path, replacement, error) in [
        (
            "/event_inventory",
            Some(Json::Null),
            "/event_inventory is not a non-empty object",
        ),
        (
            "/raw_outputs",
            Some(Json::Null),
            "/raw_outputs is not a non-empty object",
        ),
        (
            "/event_inventory/charged_sites",
            Some(Json::Array(Vec::new())),
            "/event_inventory/charged_sites is not a non-empty array",
        ),
        (
            "/raw_outputs/echo_standalone_evaluator/success",
            Some(Json::Object(Vec::new())),
            "/raw_outputs/echo_standalone_evaluator/success is not a non-empty array",
        ),
        (
            "/provenance/translator/version",
            Some(Json::Text(String::new())),
            "/provenance/translator/version is not non-empty text",
        ),
        (
            "/provenance/translator/version",
            None,
            "/provenance/translator/version is not non-empty text",
        ),
        (
            "/declared_ceilings",
            None,
            "/declared_ceilings is not a non-empty object",
        ),
    ] {
        let mut broken = manifest();
        match replacement {
            Some(value) => *broken.at_mut(path) = value,
            None => broken.remove(path),
        }
        assert_eq!(check(&broken), Err(error.to_owned()), "{path}");
    }
}

#[test]
fn schema_check_refuses_a_compiler_bound_in_another_tariff_or_a_u_reference() {
    let mut other = manifest();
    *other.at_mut("/compiler_bound/tariff") = Json::Text("ambyte-oracle-tariff/1".into());
    assert_eq!(
        check(&other),
        Err(
            "/compiler_bound must be labelled compiler bound, with a value in ambyte-tariff/2"
                .to_owned()
        )
    );
    let mut referenced = manifest();
    let Json::Object(fields) = &mut referenced else {
        panic!("manifest object")
    };
    fields.push((
        "reference".to_owned(),
        Json::Object(vec![("note".to_owned(), Json::Text("U_reference".into()))]),
    ));
    assert_eq!(
        check(&referenced),
        Err("/reference: the manifest records no U_reference".to_owned())
    );
}

#[test]
fn schema_check_refuses_a_missing_or_unsupported_schema() {
    let mut missing = manifest();
    missing.remove("/schema");
    let error = Err("/schema is not echo.ambyte-node-atom-read-manifest/v1".to_owned());
    assert_eq!(check(&missing), error);
    let mut unsupported = manifest();
    *unsupported.at_mut("/schema") = Json::Text("unsupported/v99".into());
    assert_eq!(check(&unsupported), error);
}

#[test]
fn schema_check_refuses_a_manifest_without_the_oracle_outputs() {
    let mut missing = manifest();
    missing.remove("/raw_outputs/oracle_translated_plan");
    assert_eq!(
        check(&missing),
        Err("/raw_outputs/oracle_translated_plan is not a non-empty object".to_owned())
    );
}

#[test]
fn schema_check_refuses_a_null_charged_site() {
    let mut null = manifest();
    *null.at_mut("/event_inventory/charged_sites") = Json::Array(vec![Json::Null]);
    assert_eq!(
        check(&null),
        Err("/event_inventory/charged_sites/0 is not a non-empty object".to_owned())
    );
}

/// Every path in the manifest, in document order, root excluded.
fn paths(value: &Json, path: &str, out: &mut Vec<String>) {
    let children: Vec<(String, &Json)> = match value {
        Json::Object(fields) => fields
            .iter()
            .map(|(key, field)| (format!("{path}/{key}"), field))
            .collect(),
        Json::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, item)| (format!("{path}/{index}"), item))
            .collect(),
        _ => Vec::new(),
    };
    for (at, child) in children {
        out.push(at.clone());
        paths(child, &at, out);
    }
}

/// A value of another JSON type than `value`.
fn wrong_type(value: &Json) -> Json {
    match value {
        Json::Text(_) => Json::Number(0),
        Json::Number(_) => Json::Text("0".into()),
        Json::Object(_) => Json::Array(vec![Json::Text("x".into())]),
        Json::Array(_) => Json::Object(vec![("x".into(), Json::Text("x".into()))]),
        Json::Null | Json::Bool(_) => Json::Text("x".into()),
    }
}

/// Removing, nulling or retyping any field of the manifest is refused.
/// Array elements are nulled and retyped but not removed: the number of
/// recorded rows is evidence content, not schema, and the counter replay
/// reads whatever rows remain.
#[test]
fn schema_check_refuses_every_removed_nulled_or_retyped_path() {
    let original = manifest();
    let mut all = Vec::new();
    paths(&original, "", &mut all);
    let mut accepted = Vec::new();
    for path in &all {
        let (parent, _) = path.rsplit_once('/').unwrap();
        let in_object = matches!(original.at(parent), Some(Json::Object(_)));
        let mut mutations = vec![
            ("null", Json::Null),
            ("wrong type", wrong_type(original.at(path).unwrap())),
        ];
        if in_object {
            mutations.push(("removed", Json::Null));
        }
        for (name, replacement) in mutations {
            let mut mutated = original.clone();
            if name == "removed" {
                mutated.remove(path);
            } else {
                *mutated.at_mut(path) = replacement;
            }
            if check(&mutated).is_ok() {
                accepted.push(format!("{name} {path}"));
            }
        }
    }
    assert_eq!(all.len(), 296, "paths swept");
    assert!(
        accepted.is_empty(),
        "{} mutations accepted:\n{}",
        accepted.len(),
        accepted.join("\n")
    );
}

/// The design document that owns the bounded-read requirement `R` (ruling
/// C006, "Internal limits"). The tests below read `R` and its derivation
/// from it, so the published values are the ones checked.
const DESIGN: &str = include_str!("../../../docs/architecture/one-admission-path.md");

/// The cells of one Markdown table row, trimmed; `None` for any other line.
fn cells(line: &str) -> Option<Vec<&str>> {
    let row = line.trim().strip_prefix('|')?.strip_suffix('|')?;
    Some(row.split('|').map(str::trim).collect())
}

/// The body rows of the design's table whose caption starts with `caption`
/// (for example `_Table 31f.`): the table that ends just above it.
fn design_table(caption: &str) -> Vec<Vec<&'static str>> {
    let lines: Vec<&'static str> = DESIGN.lines().collect();
    let end = lines
        .iter()
        .position(|line| line.starts_with(caption))
        .unwrap_or_else(|| panic!("the design has no table captioned {caption}"));
    let mut start = end;
    while start > 0 && (lines[start - 1].starts_with('|') || lines[start - 1].is_empty()) {
        start -= 1;
    }
    lines[start..end]
        .iter()
        .filter_map(|line| cells(line))
        .skip(2)
        .collect()
}

/// A published integer, with thousands separators allowed.
fn integer(cell: &str) -> u64 {
    cell.replace(',', "")
        .parse()
        .unwrap_or_else(|_| panic!("{cell:?} is not an integer"))
}

/// Counters that are affine in the payload length `n` and the expected
/// length `e`: steps, allocation `a + an * n + ae * e`, reads, read bytes
/// `rb * n` (columns of Tables 31f and 31h).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Affine {
    steps: u64,
    allocation: u64,
    allocation_per_n: u64,
    allocation_per_e: u64,
    reads: u64,
    read_bytes_per_n: u64,
}

impl Affine {
    fn parse(numbers: &[&str]) -> Self {
        let [steps, allocation, per_n, per_e, reads, read_bytes] = numbers else {
            panic!("six numeric columns expected: {numbers:?}");
        };
        Self {
            steps: integer(steps),
            allocation: integer(allocation),
            allocation_per_n: integer(per_n),
            allocation_per_e: integer(per_e),
            reads: integer(reads),
            read_bytes_per_n: integer(read_bytes),
        }
    }

    fn plus(self, other: Self) -> Self {
        Self {
            steps: self.steps + other.steps,
            allocation: self.allocation + other.allocation,
            allocation_per_n: self.allocation_per_n + other.allocation_per_n,
            allocation_per_e: self.allocation_per_e + other.allocation_per_e,
            reads: self.reads + other.reads,
            read_bytes_per_n: self.read_bytes_per_n + other.read_bytes_per_n,
        }
    }

    fn allocated(self, n: u64, e: u64) -> u64 {
        self.allocation + self.allocation_per_n * n + self.allocation_per_e * e
    }
}

/// Table 31f: the numbered rows (the two excluded sites have no number).
fn table_31f() -> Vec<(u64, Affine)> {
    design_table("_Table 31f.")
        .into_iter()
        .filter(|row| row[0] != "—")
        .map(|row| (integer(row[0]), Affine::parse(&row[4..10])))
        .collect()
}

/// Table 31h: each outcome's last row of Table 31f and its published sums.
fn table_31h() -> Vec<(&'static str, u64, Affine)> {
    design_table("_Table 31h.")
        .into_iter()
        .map(|row| (row[0], integer(row[1]), Affine::parse(&row[2..8])))
        .collect()
}

/// The published stop sums of the outcome named `outcome` in Table 31h.
fn stop(outcome: &str) -> Affine {
    table_31h()
        .into_iter()
        .find(|row| row.0 == outcome)
        .unwrap_or_else(|| panic!("Table 31h has no outcome {outcome}"))
        .2
}

/// Table 31g: the published `R` of the retained package, by ceiling.
fn published_r(ceiling: &str) -> u64 {
    let row = design_table("_Table 31g.")
        .into_iter()
        .find(|row| row[0] == ceiling)
        .unwrap_or_else(|| panic!("Table 31g has no row for {ceiling}"));
    integer(row[2])
}

/// Table 31i: `(largest length, head bytes)`, in ascending order.
fn table_31i() -> Vec<(u64, u64)> {
    design_table("_Table 31i.")
        .into_iter()
        .map(|row| (integer(row[0]), integer(row[1])))
        .collect()
}

/// The length of the canonical CBOR byte string of `n` bytes: its head
/// from Table 31i, and `n` (Table 31f caption, `h(n)`).
fn encoded_bytes(n: u64) -> u64 {
    head_bytes(n) + n
}

/// `h(n)` from Table 31i: the head bytes of the first row whose largest
/// length is at least `n`.
fn head_bytes(n: u64) -> u64 {
    table_31i()
        .into_iter()
        .find(|row| n <= row.0)
        .map_or_else(|| panic!("Table 31i has no row for {n}"), |row| row.1)
}

/// flyingrobots/echo#1080: Table 31i's head widths agree with the encoder
/// at each largest length and the next length. An unsigned integer's head
/// has the byte string's width; byte strings are also encoded up to the
/// three-byte boundary.
#[test]
fn published_head_widths_match_the_encoder() {
    use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};
    let rows = table_31i();
    assert_eq!(
        rows.last().map(|row| row.0),
        Some(u64::MAX),
        "the last row covers u64"
    );
    for (index, (largest, head)) in rows.iter().copied().enumerate() {
        let mut lengths = vec![(largest, head)];
        if let Some(next) = rows.get(index + 1) {
            lengths.push((largest + 1, next.1));
        }
        for (length, head) in lengths {
            let integer = encode(&Value::Integer(i128::from(length))).unwrap();
            assert_eq!(integer.len() as u64, head, "head of {length}");
            assert_eq!(head_bytes(length), head, "h({length})");
            if length <= 65_536 {
                let bytes =
                    encode(&Value::Bytes(vec![0; usize::try_from(length).unwrap()])).unwrap();
                assert_eq!(bytes.len() as u64, head + length, "byte string of {length}");
            }
        }
    }
}

/// `M`, the read binding's byte maximum, from the manifest; the input's
/// `expected` has the same type, `jedit.text@1.FactBytes`, so `E = M`.
fn declared_maximum() -> u64 {
    match manifest().at("/declared_ceilings/read_max_bytes/value") {
        Some(Json::Number(number)) => *number,
        other => panic!("read_max_bytes is not a number: {other:?}"),
    }
}

/// flyingrobots/echo#1080: the design states `R`, one row per execution
/// ceiling, and its site table cites every locator of Table 31a and every
/// C005 site in its "Ruling locator" column.
#[test]
fn r_derivation_covers_every_site() {
    assert!(
        !DESIGN.contains("**`R` is not yet derived.**"),
        "C006 rule 3 still says that `R` is not yet derived"
    );
    for ceiling in ["Steps", "Allocation", "Output", "Read count", "Read bytes"] {
        published_r(ceiling);
    }
    let cited: Vec<&str> = design_table("_Table 31f.")
        .into_iter()
        .map(|row| row[1])
        .collect();
    let table_31a: Vec<&str> = design_table("_Table 31a.")
        .into_iter()
        .map(|row| row[1])
        .collect();
    assert_eq!(table_31a.len(), 6, "Table 31a has six site rows");
    // C005, "What counts as the proof": the step sites and the meter.
    let c005 = [
        "`edict_read/evaluate.rs:69`",
        "`edict_read/evaluate.rs:201`",
        "`edict_pure/evaluate.rs:76-92`",
    ];
    for site in table_31a.into_iter().chain(c005) {
        assert!(
            cited.contains(&site),
            "Table 31f does not cite {site} in its ruling-locator column"
        );
    }
}

/// flyingrobots/echo#1080: each outcome's published sums in Table 31h are
/// the sum of Table 31f's rows up to its last row, and `R` in Table 31g is
/// the success row at `n = M`, `e = E`, dominating every other stop point.
#[test]
fn published_r_is_the_sum_of_its_rows() {
    let rows = table_31f();
    let numbers: Vec<u64> = rows.iter().map(|row| row.0).collect();
    assert_eq!(
        numbers,
        (0..=20).collect::<Vec<_>>(),
        "rows 0 to 20 in run order"
    );
    for (outcome, last, published) in table_31h() {
        let sum = rows
            .iter()
            .filter(|row| row.0 <= last)
            .fold(Affine::default(), |sum, row| sum.plus(row.1));
        assert_eq!(sum, published, "Table 31h, {outcome}");
    }
    let m = declared_maximum();
    let success = stop("Success");
    assert_eq!(published_r("Steps"), success.steps);
    assert_eq!(published_r("Allocation"), success.allocated(m, m));
    assert_eq!(published_r("Output"), encoded_bytes(m));
    assert_eq!(published_r("Read count"), success.reads);
    assert_eq!(published_r("Read bytes"), success.read_bytes_per_n * m);
    // The formula column states the same success row symbolically.
    let formula = |ceiling: &str| {
        design_table("_Table 31g.")
            .into_iter()
            .find(|row| row[0] == ceiling)
            .map(|row| row[1])
            .unwrap()
    };
    let with_commas = |value: u64| {
        let digits = value.to_string();
        let mut grouped = String::new();
        for (index, digit) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(digit);
        }
        grouped
    };
    assert_eq!(formula("Steps"), success.steps.to_string());
    assert_eq!(
        formula("Allocation"),
        format!(
            "`{} + {}M + {}E`",
            with_commas(success.allocation),
            success.allocation_per_n,
            success.allocation_per_e
        )
    );
    assert_eq!(formula("Output"), "`h(M) + M`");
    assert_eq!(formula("Read count"), success.reads.to_string());
    assert_eq!(success.read_bytes_per_n, 1);
    assert_eq!(formula("Read bytes"), "`M`");
    for (outcome, _, sums) in table_31h() {
        assert!(sums.steps <= published_r("Steps"), "{outcome}: steps");
        assert!(
            sums.allocated(m, m) <= published_r("Allocation"),
            "{outcome}: allocation"
        );
        assert!(sums.reads <= published_r("Read count"), "{outcome}: reads");
        assert!(
            sums.read_bytes_per_n * m <= published_r("Read bytes"),
            "{outcome}: read bytes"
        );
    }
}

/// flyingrobots/echo#1080: the retained package's declared ceilings meet
/// the published `R`.
#[test]
fn retained_ceilings_meet_r() {
    let manifest = manifest();
    let ceiling = |name: &str| match manifest.at(&format!("/declared_ceilings/{name}/value")) {
        Some(Json::Number(number)) => *number,
        other => panic!("{name} is not a number: {other:?}"),
    };
    for (component, declared) in [
        ("Steps", "max_steps"),
        ("Allocation", "max_allocated_bytes"),
        ("Output", "max_output_bytes"),
        ("Read count", "max_reads"),
        ("Read bytes", "max_read_bytes"),
    ] {
        assert!(
            published_r(component) <= ceiling(declared),
            "{component}: R {} above {declared} {}",
            published_r(component),
            ceiling(declared)
        );
    }
}

/// Reruns the standalone read evaluator over every row the manifest records,
/// under the manifest's host limits, and compares each actual counter. The
/// manifest is the only source of the expected figures.
#[cfg(feature = "trusted_runtime")]
mod counters {
    use super::{manifest, text, Json, PACKAGE_HEX};
    use echo_edict_canonical::{encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value};
    use warp_core::edict_pure::{EvaluationError, EvaluationLimits};
    use warp_core::edict_read::{
        evaluate, ReadBasis, ReadError, ReadLimits, ReadObstruction, ReadResult, ReadView,
    };
    use warp_core::{
        make_node_id, make_type_id, AtomPayload, AttachmentValue, GraphStore, NodeKey, NodeRecord,
        WorldlineFrontier, WorldlineId, WorldlineState,
    };

    const OUTPUTS: &str = "/raw_outputs/echo_standalone_evaluator";

    fn number(value: &Json, path: &str) -> u64 {
        match value.at(path) {
            Some(Json::Number(number)) => *number,
            other => panic!("manifest field {path} is not a number: {other:?}"),
        }
    }

    fn limits(manifest: &Json) -> ReadLimits {
        let limit = |name: &str| {
            number(
                manifest,
                &format!("/provenance/echo_measurement/host_limits/{name}"),
            )
        };
        ReadLimits {
            evaluation: EvaluationLimits {
                max_package_bytes: usize::try_from(limit("max_package_bytes")).unwrap(),
                max_input_bytes: usize::try_from(limit("max_input_bytes")).unwrap(),
                max_steps: limit("max_steps"),
                max_allocated_bytes: limit("max_allocated_bytes"),
                max_output_bytes: limit("max_output_bytes"),
            },
            max_reads: limit("max_reads"),
            max_read_bytes: limit("max_read_bytes"),
        }
    }

    fn record(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
        Value::Map(
            fields
                .into_iter()
                .map(|(key, value)| (Value::Text(key.into()), value))
                .collect(),
        )
    }

    /// The store the manifest describes: one `document` atom at node `first`;
    /// node `absent` is never stored.
    fn frontier(payload: &[u8]) -> (WorldlineFrontier, NodeKey, NodeKey) {
        let mut store = GraphStore::default();
        let id = make_node_id("first");
        store.insert_node(
            id,
            NodeRecord {
                ty: make_type_id("node"),
            },
        );
        store.set_node_attachment(
            id,
            Some(AttachmentValue::Atom(AtomPayload {
                type_id: make_type_id("document"),
                bytes: payload.to_vec().into(),
            })),
        );
        let warp_id = store.warp_id();
        let stored = NodeKey {
            warp_id,
            local_id: id,
        };
        let absent = NodeKey {
            warp_id,
            local_id: make_node_id("absent"),
        };
        let state = WorldlineState::from_root_store(store, id).unwrap();
        (
            WorldlineFrontier::new(WorldlineId::from_bytes([7; 32]), state),
            stored,
            absent,
        )
    }

    /// The store of [`frontier`] with a `Descend` attachment, which is not
    /// an atom, at node `first` in place of the atom.
    fn non_atom_frontier() -> (WorldlineFrontier, NodeKey, NodeKey) {
        let (frontier, stored, absent) = frontier(&[]);
        let mut store = frontier.state().store(&stored.warp_id).unwrap().clone();
        store.set_node_attachment(
            stored.local_id,
            Some(AttachmentValue::Descend(stored.warp_id)),
        );
        let state = WorldlineState::from_root_store(store, stored.local_id).unwrap();
        (
            WorldlineFrontier::new(WorldlineId::from_bytes([7; 32]), state),
            stored,
            absent,
        )
    }

    /// One row's run: the stored payload, the node read, the read type and the
    /// input's expected value.
    struct Case {
        frontier: WorldlineFrontier,
        key: NodeKey,
        read_type: String,
        expected: Vec<u8>,
    }

    impl Case {
        fn from_row(row: &Json) -> Case {
            let payload = match (row.field("payload"), row.field("payload_bytes")) {
                (Some(Json::Text(payload)), None) => payload.as_bytes().to_vec(),
                (None, Some(Json::Number(length))) => {
                    vec![b'a'; usize::try_from(*length).unwrap()]
                }
                other => panic!("a row states exactly one of payload and payload_bytes: {other:?}"),
            };
            let expected = row
                .field("expected")
                .and_then(Json::as_text)
                .map_or_else(|| payload.clone(), |text| text.as_bytes().to_vec());
            let (frontier, stored, absent) = frontier(&payload);
            let key = match row.field("node").and_then(Json::as_text) {
                None | Some("stored") => stored,
                Some("absent") => absent,
                Some(other) => panic!("unknown node {other}"),
            };
            let read_type = row
                .field("read_type")
                .and_then(Json::as_text)
                .unwrap_or("document")
                .to_owned();
            Case {
                frontier,
                key,
                read_type,
                expected,
            }
        }

        fn run(&self, limits: ReadLimits) -> Result<ReadResult, ReadError> {
            let aperture = [self.key];
            let view =
                ReadView::new(&self.frontier, ReadBasis::at(&self.frontier), &aperture).unwrap();
            let input = encode(&record([
                (
                    "address",
                    record([
                        ("warpId", Value::Bytes(self.key.warp_id.0.to_vec())),
                        ("nodeId", Value::Bytes(self.key.local_id.0.to_vec())),
                        (
                            "typeId",
                            Value::Bytes(make_type_id(&self.read_type).0.to_vec()),
                        ),
                    ]),
                ),
                ("expected", Value::Bytes(self.expected.clone())),
            ]))
            .unwrap();
            let manifest = manifest();
            let package = hex::decode(PACKAGE_HEX.trim()).unwrap();
            let pin = hex::decode(text(&manifest, "/package/operation_package_digest/digest"))
                .unwrap()
                .try_into()
                .unwrap();
            evaluate(&package, pin, &input, &view, limits)
        }
    }

    fn rows<'a>(manifest: &'a Json, kind: &str) -> &'a [Json] {
        match manifest.at(&format!("{OUTPUTS}/{kind}")) {
            Some(Json::Array(rows)) => rows,
            other => panic!("{OUTPUTS}/{kind} is not an array: {other:?}"),
        }
    }

    /// The least ceiling in `0..=high` for which `reaches` holds; `reaches`
    /// is monotonic in the ceiling.
    fn least(high: u64, reaches: impl Fn(u64) -> bool) -> u64 {
        let (mut low, mut high) = (0, high);
        assert!(reaches(high), "the host ceiling must reach the outcome");
        while low < high {
            let middle = low + (high - low) / 2;
            if reaches(middle) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        low
    }

    /// A successful run of the retained program on an `n`-byte payload whose
    /// input `expected` equals the payload, so the comparison runs in full.
    fn retained_success(n: usize) -> ReadResult {
        let manifest = manifest();
        let payload = vec![b'a'; n];
        let (frontier, key, _) = frontier(&payload);
        Case {
            frontier,
            key,
            read_type: "document".to_owned(),
            expected: payload,
        }
        .run(limits(&manifest))
        .unwrap()
    }

    /// Ruling C011, rule 2: under this kind's meter neither read delivery
    /// (`edict_read/evaluate.rs`, node-atom delivery) nor bytes equality of the
    /// retained program's two operand forms charges a step per byte. Under the
    /// shared meter the two runs differ by 64 + 64 steps (manifest: 67 and 195).
    #[test]
    fn bounded_read_meter_charges_no_step_per_byte() {
        let (empty, full) = (retained_success(0), retained_success(64));
        assert_eq!(
            (empty.read_bytes, full.read_bytes),
            (0, 64),
            "both runs deliver their payload"
        );
        assert_eq!(
            full.steps, empty.steps,
            "steps at n = 64 ({}) equal steps at n = 0 ({})",
            full.steps, empty.steps
        );
    }

    proptest::proptest! {
        /// The retained program's step count is constant in the payload length
        /// under this kind's meter (C011, rule 2).
        #[test]
        fn bounded_read_meter_step_count_is_constant_in_payload_length(n in 0_usize..=4096) {
            proptest::prop_assert_eq!(retained_success(n).steps, retained_success(0).steps);
        }
    }

    /// The five counters of a successful run.
    fn counters(result: &ReadResult) -> [u64; 5] {
        [
            result.steps,
            result.allocated_bytes,
            result.output.len() as u64,
            result.reads,
            result.read_bytes,
        ]
    }

    /// The counters Table 31h publishes for a success at `n` with `e = n`.
    fn published_success(n: u64) -> [u64; 5] {
        let success = super::stop("Success");
        [
            success.steps,
            success.allocated(n, n),
            super::encoded_bytes(n),
            success.reads,
            success.read_bytes_per_n * n,
        ]
    }

    /// Table 31g's `R`, in the order of [`counters`].
    fn published_requirement() -> [u64; 5] {
        ["Steps", "Allocation", "Output", "Read count", "Read bytes"].map(super::published_r)
    }

    fn within(measured: [u64; 5], bound: [u64; 5]) -> bool {
        measured
            .iter()
            .zip(bound)
            .all(|(value, bound)| *value <= bound)
    }

    /// The derivation of `R` covers the retained package: it has the
    /// retained shape, with `M = E` the declared read maximum.
    #[test]
    fn retained_package_has_the_retained_shape() {
        let manifest = manifest();
        let package = hex::decode(PACKAGE_HEX.trim()).unwrap();
        let pin = hex::decode(text(&manifest, "/package/operation_package_digest/digest"))
            .unwrap()
            .try_into()
            .unwrap();
        let m = super::declared_maximum();
        assert_eq!(
            warp_core::edict_read::retained_read_shape(&package, pin).unwrap(),
            Some(warp_core::edict_read::RetainedReadShape {
                read_max_bytes: m,
                expected_max_bytes: m,
            })
        );
    }

    /// flyingrobots/echo#1080: successful runs of the retained program reach
    /// exactly Table 31h's success row, within Table 31g's `R`, at `n = 0`,
    /// small sizes and `n = M`, where the run completes and reaches `R`.
    #[test]
    fn r_bound_holds_at_zero_and_m() {
        let m = super::declared_maximum();
        let requirement = published_requirement();
        for n in [0, 1, 5, 64, m] {
            let measured = counters(&retained_success(usize::try_from(n).unwrap()));
            assert_eq!(
                measured,
                published_success(n),
                "Table 31h success at n = {n}"
            );
            assert!(within(measured, requirement), "R holds at n = {n}");
        }
        assert_eq!(
            counters(&retained_success(usize::try_from(m).unwrap())),
            requirement,
            "R is reached at n = M"
        );
        for n in [0, 1, 5, 64, m] {
            replay_success(n);
        }
    }

    /// `limits` with its five execution ceilings set to `[steps, allocation,
    /// output, reads, read_bytes]`, all together.
    fn exact_limits(
        limits: ReadLimits,
        [steps, allocation, output, reads, read_bytes]: [u64; 5],
    ) -> ReadLimits {
        let mut exact = limits;
        exact.evaluation.max_steps = steps;
        exact.evaluation.max_allocated_bytes = allocation;
        exact.evaluation.max_output_bytes = output;
        exact.max_reads = reads;
        exact.max_read_bytes = read_bytes;
        exact
    }

    /// For each ceiling of `exact` above zero, `exact` with that one ceiling
    /// lowered by one unit, and the specific error the run must then end in.
    fn one_below(exact: ReadLimits) -> Vec<(&'static str, ReadLimits, ReadError)> {
        let mut out = Vec::new();
        let evaluation = |error| ReadError::Evaluation(error);
        if exact.evaluation.max_steps > 0 {
            let mut below = exact;
            below.evaluation.max_steps -= 1;
            out.push((
                "step",
                below,
                evaluation(EvaluationError::StepBudgetExceeded),
            ));
        }
        if exact.evaluation.max_allocated_bytes > 0 {
            let mut below = exact;
            below.evaluation.max_allocated_bytes -= 1;
            out.push((
                "allocation byte",
                below,
                evaluation(EvaluationError::AllocationBudgetExceeded),
            ));
        }
        if exact.max_reads > 0 {
            let mut below = exact;
            below.max_reads -= 1;
            out.push(("read", below, ReadError::ReadCountExceeded));
        }
        if exact.max_read_bytes > 0 {
            let mut below = exact;
            below.max_read_bytes -= 1;
            out.push(("read byte", below, ReadError::ReadBytesExceeded));
        }
        out
    }

    /// A success at `n` with `e = n`, replayed with every ceiling at exactly
    /// Table 31h's figures (output `h(n) + n`): it returns its value. One
    /// unit below each nonzero ceiling it ends in that ceiling's error.
    fn replay_success(n: u64) {
        let payload = vec![b'a'; usize::try_from(n).unwrap()];
        let (frontier, key, _) = frontier(&payload);
        let case = Case {
            frontier,
            key,
            read_type: "document".to_owned(),
            expected: payload.clone(),
        };
        let exact = exact_limits(limits(&manifest()), published_success(n));
        let result = case
            .run(exact)
            .unwrap_or_else(|error| panic!("n = {n} at its published limits: {error:?}"));
        assert_eq!(
            result.output,
            encode(&Value::Bytes(payload)).unwrap(),
            "the value at n = {n}"
        );
        for (axis, below, error) in one_below(exact) {
            assert_eq!(
                case.run(below).err(),
                Some(error),
                "n = {n}: one {axis} below"
            );
        }
        let mut below = exact;
        below.evaluation.max_output_bytes -= 1;
        assert_eq!(
            case.run(below).err(),
            Some(ReadError::Evaluation(EvaluationError::OutputBudgetExceeded)),
            "n = {n}: one output byte below"
        );
    }

    /// One failing run: `payload` stored at the stored node, the address
    /// `node` read as `read_type`, `expected` in the input, and the aperture
    /// empty or holding the address.
    struct Failure {
        outcome: &'static str,
        /// The exact end of the run: `None` for an address outside the
        /// aperture, otherwise the authored coordinate and the cause.
        end: Option<(&'static str, ReadObstruction)>,
        /// Whether the stored node's attachment is an atom; otherwise it is
        /// a `Descend` attachment, which is not an atom.
        atom: bool,
        payload: usize,
        node: &'static str,
        read_type: &'static str,
        expected: usize,
        in_aperture: bool,
    }

    impl Failure {
        fn run(&self, limits: ReadLimits) -> Result<ReadResult, ReadError> {
            let payload = vec![b'a'; self.payload];
            let (frontier, stored, absent) = if self.atom {
                frontier(&payload)
            } else {
                non_atom_frontier()
            };
            let key = if self.node == "absent" {
                absent
            } else {
                stored
            };
            let aperture: Vec<NodeKey> = if self.in_aperture {
                vec![key]
            } else {
                Vec::new()
            };
            let view = ReadView::new(&frontier, ReadBasis::at(&frontier), &aperture).unwrap();
            let input = encode(&record([
                (
                    "address",
                    record([
                        ("warpId", Value::Bytes(key.warp_id.0.to_vec())),
                        ("nodeId", Value::Bytes(key.local_id.0.to_vec())),
                        (
                            "typeId",
                            Value::Bytes(make_type_id(self.read_type).0.to_vec()),
                        ),
                    ]),
                ),
                ("expected", Value::Bytes(vec![b'b'; self.expected])),
            ]))
            .unwrap();
            let manifest = manifest();
            let package = hex::decode(PACKAGE_HEX.trim()).unwrap();
            let pin = hex::decode(text(&manifest, "/package/operation_package_digest/digest"))
                .unwrap()
                .try_into()
                .unwrap();
            evaluate(&package, pin, &input, &view, limits)
        }

        /// The payload length the published allocation counts: what was
        /// delivered, so 0 for a failed lookup.
        fn delivered(&self) -> u64 {
            if self.outcome == "Guard false" {
                self.payload as u64
            } else {
                0
            }
        }
    }

    /// flyingrobots/echo#1080: every failure outcome stops where Table 31h
    /// says, observed as its least step and allocation ceilings. Unequal
    /// lengths (`e != n`) separate the two allocation coefficients.
    #[test]
    fn failures_stop_where_table_31h_says() {
        let m = usize::try_from(super::declared_maximum()).unwrap();
        let lookup = "Missing, not an atom, wrong type, or longer than `M`";
        let (missing, malformed, guard) = (
            "text.FactMissing",
            "text.FactMalformed",
            "text.BasisNotCanonical",
        );
        let case = |outcome, end, atom, payload, node, read_type, expected, in_aperture| Failure {
            outcome,
            end,
            atom,
            payload,
            node,
            read_type,
            expected,
            in_aperture,
        };
        let cases = [
            case(
                "Address outside the aperture",
                None,
                true,
                5,
                "stored",
                "document",
                5,
                false,
            ),
            case(
                lookup,
                Some((missing, ReadObstruction::Missing)),
                true,
                5,
                "absent",
                "document",
                m,
                true,
            ),
            case(
                lookup,
                Some((malformed, ReadObstruction::AtomRequired)),
                false,
                0,
                "stored",
                "document",
                4,
                true,
            ),
            case(
                lookup,
                Some((malformed, ReadObstruction::TypeMismatch)),
                true,
                5,
                "stored",
                "other",
                3,
                true,
            ),
            case(
                lookup,
                Some((malformed, ReadObstruction::AtomTooLarge)),
                true,
                m + 1,
                "stored",
                "document",
                0,
                true,
            ),
            case(
                "Guard false",
                Some((guard, ReadObstruction::Guard)),
                true,
                5,
                "stored",
                "document",
                2,
                true,
            ),
            case(
                "Guard false",
                Some((guard, ReadObstruction::Guard)),
                true,
                5,
                "stored",
                "document",
                8,
                true,
            ),
            case(
                "Guard false",
                Some((guard, ReadObstruction::Guard)),
                true,
                m,
                "stored",
                "document",
                0,
                true,
            ),
            case(
                "Guard false",
                Some((guard, ReadObstruction::Guard)),
                true,
                0,
                "stored",
                "document",
                m,
                true,
            ),
        ];
        let limits = limits(&manifest());
        // The node the out-of-aperture case addresses: the stored node, whose
        // key does not depend on the payload.
        let (_, stored, _) = frontier(&[]);
        for case in &cases {
            let label = format!(
                "{} (end {:?}, n = {}, e = {})",
                case.outcome, case.end, case.payload, case.expected
            );
            let ends_as_published = |ended: &Result<ReadResult, ReadError>| match case.end {
                None => *ended == Err(ReadError::OutsideAperture(stored)),
                Some((coordinate, cause)) => {
                    *ended
                        == Err(ReadError::Obstructed {
                            coordinate: coordinate.to_owned(),
                            cause,
                        })
                }
            };
            let ended = case.run(limits);
            assert!(ends_as_published(&ended), "{label}: {ended:?}");
            let published = super::stop(case.outcome);
            let exact = exact_limits(
                limits,
                [
                    published.steps,
                    published.allocated(case.delivered(), case.expected as u64),
                    // Every failure stops before result encoding.
                    0,
                    published.reads,
                    published.read_bytes_per_n * case.delivered(),
                ],
            );
            let ended = case.run(exact);
            assert!(
                ends_as_published(&ended),
                "{label}: at the published limits: {ended:?}"
            );
            for (axis, below, error) in one_below(exact) {
                assert_eq!(
                    case.run(below),
                    Err(error),
                    "{label}: one {axis} below the published limit"
                );
            }
        }
    }

    /// flyingrobots/echo#1080: successes at 24 payload lengths drawn from
    /// `0 ..= M` reach Table 31h's success row within `R`. The lengths come
    /// from a fixed SplitMix64 stream, so every run checks the same lengths
    /// and nothing reads the environment; edit `SEED` to check others.
    #[test]
    fn r_bound_holds_over_payload_lengths() {
        const SEED: u64 = 0x8080_8080_8080_8080;
        let m = super::declared_maximum();
        let requirement = published_requirement();
        let mut state = SEED;
        for _ in 0..24 {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut mixed = state;
            mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            let n = (mixed ^ (mixed >> 31)) % (m + 1);
            let measured = counters(&retained_success(usize::try_from(n).unwrap()));
            assert_eq!(measured, published_success(n), "n = {n}");
            assert!(within(measured, requirement), "R at n = {n}");
            replay_success(n);
        }
    }

    #[test]
    fn successful_rows_reproduce_their_counters() {
        let manifest = manifest();
        let limits = limits(&manifest);
        for (index, row) in rows(&manifest, "success").iter().enumerate() {
            let result = Case::from_row(row).run(limits).unwrap();
            let observed = [
                result.steps,
                result.allocated_bytes,
                result.reads,
                result.read_bytes,
            ];
            let recorded = ["steps", "allocated_bytes", "reads", "read_bytes"]
                .map(|name| number(row, &format!("/{name}/value")));
            assert_eq!(observed, recorded, "success row {index}");
        }
    }

    #[test]
    fn failing_rows_reach_their_failure_at_the_recorded_least_ceilings() {
        let manifest = manifest();
        let limits = limits(&manifest);
        for (index, row) in rows(&manifest, "failures").iter().enumerate() {
            let case = Case::from_row(row);
            let Err(ReadError::Obstructed { coordinate, cause }) = case.run(limits) else {
                panic!("failure row {index} must end in an authored obstruction");
            };
            assert_eq!(coordinate, text(row, "/coordinate"), "failure row {index}");
            let recorded_cause = match text(row, "/cause") {
                "Missing" => ReadObstruction::Missing,
                "TypeMismatch" => ReadObstruction::TypeMismatch,
                "AtomTooLarge" => ReadObstruction::AtomTooLarge,
                "Guard" => ReadObstruction::Guard,
                other => panic!("unknown cause {other}"),
            };
            assert_eq!(cause, recorded_cause, "failure row {index}");
            let steps = least(limits.evaluation.max_steps, |max_steps| {
                let mut limited = limits;
                limited.evaluation.max_steps = max_steps;
                case.run(limited) != Err(ReadError::Evaluation(EvaluationError::StepBudgetExceeded))
            });
            let allocated = least(limits.evaluation.max_allocated_bytes, |max_allocated| {
                let mut limited = limits;
                limited.evaluation.max_allocated_bytes = max_allocated;
                case.run(limited)
                    != Err(ReadError::Evaluation(
                        EvaluationError::AllocationBudgetExceeded,
                    ))
            });
            assert_eq!(
                [steps, allocated],
                [
                    number(row, "/least_max_steps/value"),
                    number(row, "/least_max_allocated_bytes/value")
                ],
                "failure row {index}"
            );
        }
    }
}
