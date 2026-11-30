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
const LABELS: [&str; 5] = [
    "actual counter",
    "actual dependency",
    "declared ceiling",
    "U_reference",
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
/// identifiers, the oracle's test coefficients, and the inputs of the
/// standalone runs. A `*` matches one array index or object key.
const STRUCTURAL_NUMBERS: [&str; 6] = [
    "/package/byte_length",
    "/event_inventory/charged_sites/*/site",
    "/reference/U_reference/coefficients/*",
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

/// The fields issue #1036 requires, each with its shape. Text, objects and
/// arrays must be non-empty.
const REQUIRED: [(&str, Shape); 21] = [
    ("/provenance/compiler/commit", Shape::Text),
    ("/provenance/echo_publication/commit", Shape::Text),
    ("/provenance/echo_measurement/commit", Shape::Text),
    ("/provenance/echo_measurement/reproduced_by", Shape::Text),
    ("/provenance/echo_measurement/host_limits", Shape::Object),
    ("/provenance/oracle/commit", Shape::Text),
    ("/provenance/translator/name", Shape::Text),
    ("/provenance/translator/version", Shape::Text),
    ("/package/byte_length", Shape::Number),
    ("/package/sha256", Shape::Text),
    ("/package/hex_file/sha256", Shape::Text),
    ("/package/operation_package_digest/digest", Shape::Text),
    ("/event_inventory", Shape::Object),
    ("/event_inventory/charged_sites", Shape::Array),
    ("/event_inventory/uncharged_constructs", Shape::Array),
    ("/event_inventory/authored_failures", Shape::Object),
    ("/declared_ceilings", Shape::Object),
    ("/reference/U_reference/value", Shape::Number),
    ("/raw_outputs", Shape::Object),
    (
        "/raw_outputs/echo_standalone_evaluator/success",
        Shape::Array,
    ),
    (
        "/raw_outputs/echo_standalone_evaluator/failures",
        Shape::Array,
    ),
];

/// Refuses a manifest whose identities are abbreviated, whose evidence is
/// unlabelled, or whose required sections are missing, null or empty. A field
/// named `commit` must hold 40 lowercase hexadecimal characters; `sha256` and
/// `digest` must hold 64. Every object carrying a `value` must carry one of
/// the five labels, and every other number must sit at a path in
/// [`STRUCTURAL_NUMBERS`]. The compiler bound must be recorded, as absent and
/// without a value.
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
    for (path, shape) in REQUIRED {
        let field = manifest.at(path);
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
    let absent = manifest.at("/compiler_bound/status") == Some(&Json::Text("absent".into()))
        && manifest.at("/compiler_bound/label") == Some(&Json::Text("compiler bound".into()))
        && manifest.at("/compiler_bound/value").is_none();
    if !absent {
        return Err(
            "/compiler_bound must be labelled compiler bound and absent, with no value".to_owned(),
        );
    }
    walk("", manifest)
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
    *unlabelled.at_mut("/reference/U_reference/label") = Json::Text("tariff".into());
    assert_eq!(
        check(&unlabelled),
        Err("/reference/U_reference has value but label Some(\"tariff\")".to_owned())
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
    unlabelled.remove("/reference/U_reference/label");
    assert_eq!(
        check(&unlabelled),
        Err("/reference/U_reference has value but label None".to_owned())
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
fn schema_check_refuses_a_compiler_bound_with_a_value() {
    let mut valued = manifest();
    let Json::Object(fields) = valued.at_mut("/compiler_bound") else {
        panic!("/compiler_bound is not an object");
    };
    fields.push(("value".to_owned(), Json::Number(12_345)));
    assert_eq!(
        check(&valued),
        Err("/compiler_bound must be labelled compiler bound and absent, with no value".to_owned())
    );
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
