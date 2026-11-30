// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The retained Ambyte bounded-read package is pinned by full identity.
//!
//! The fixture directory `fixtures/ambyte-node-atom-read/` holds the package
//! bytes, their SHA-256 and an evidence manifest. These tests recompute both
//! digests of the bytes and refuse a manifest that abbreviates an identity or
//! leaves a number without one of the five evidence labels.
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
    fn at(&self, path: &str) -> Option<&Json> {
        path.split('/')
            .skip(1)
            .try_fold(self, |value, key| value.field(key))
    }

    fn at_mut(&mut self, path: &str) -> &mut Json {
        path.split('/').skip(1).fold(self, |value, key| {
            let Json::Object(fields) = value else {
                panic!("{path} crosses a non-object");
            };
            &mut fields
                .iter_mut()
                .find(|(name, _)| name == key)
                .unwrap_or_else(|| panic!("{path} is missing"))
                .1
        })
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

/// Refuses a manifest whose identities are abbreviated or whose numbers are
/// unlabelled. A field named `commit` must hold 40 lowercase hexadecimal
/// characters; `sha256` and `digest` must hold 64. Every object carrying a
/// `value` must carry one of the five labels. The compiler bound must be
/// recorded, as absent.
fn check(manifest: &Json) -> Result<(), String> {
    fn walk(path: &str, value: &Json) -> Result<(), String> {
        match value {
            Json::Object(fields) => {
                if value.field("value").is_some() {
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
                    walk(&at, field)?;
                }
                Ok(())
            }
            Json::Array(items) => items
                .iter()
                .enumerate()
                .try_for_each(|(index, item)| walk(&format!("{path}/{index}"), item)),
            _ => Ok(()),
        }
    }
    for required in [
        "/provenance/compiler/commit",
        "/provenance/echo_publication/commit",
        "/provenance/echo_measurement/commit",
        "/provenance/oracle/commit",
        "/provenance/translator/name",
        "/package/sha256",
        "/package/operation_package_digest/digest",
        "/event_inventory",
        "/raw_outputs",
    ] {
        if manifest.at(required).is_none() {
            return Err(format!("{required} is missing"));
        }
    }
    let absent = manifest.at("/compiler_bound/status") == Some(&Json::Text("absent".into()))
        && manifest.at("/compiler_bound/label") == Some(&Json::Text("compiler bound".into()));
    if !absent {
        return Err("/compiler_bound must be labelled compiler bound and absent".to_owned());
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
    let bytes = hex::decode(PACKAGE_HEX.trim()).expect("the package file is hexadecimal");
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
