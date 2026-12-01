// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The verification rows of ruling C008 Table 56 (as amended by A1), each one
//! isolated mutation of the natively lowered `node-atom-read` package, whose
//! configuration declares no `graphReads` and so requires both fields. Each
//! mutated package and target IR is re-pinned (`change_package`,
//! `changed_target`), so no identity check stands in for the bound check, and
//! the other field is kept.

use super::{change_package, changed_target, field, fixture, request};
use echo_edict_canonical::{decode_canonical_cbor_v1 as decode, CanonicalValueV1 as Value};
use echo_edict_provider_verifier as verifier;
use verifier::ProviderRefusalKind as K;

/// C008 Tables 54 and 55.
fn bound_value(tariff: &str, units: i128) -> Value {
    Value::Map(vec![
        (
            Value::Text("tariff".to_owned()),
            Value::Text(tariff.to_owned()),
        ),
        (Value::Text("units".to_owned()), Value::Integer(units)),
    ])
}

fn replace(map: &mut Value, key: &str, value: Option<Value>) {
    let Value::Map(entries) = map else {
        panic!("map")
    };
    entries.retain(|(name, _)| name != &Value::Text(key.to_owned()));
    if let Some(value) = value {
        entries.push((Value::Text(key.to_owned()), value));
    }
}

fn with_package_bound(value: Option<Value>) -> verifier::VerificationRequestV1 {
    let mut request = request(fixture());
    change_package(&mut request, |package| {
        replace(package, "semantic_bound", value)
    });
    request
}

fn with_embedded_bound(value: Option<Value>) -> verifier::VerificationRequestV1 {
    let mut request = request(fixture());
    changed_target(&mut request, |intent| {
        replace(intent, "semanticBound", value)
    });
    request
}

fn assert_refused(request: verifier::VerificationRequestV1, kind: K, code: &str, subject: &str) {
    let refusal = verifier::verify(request).expect_err("the verifier refuses");
    assert_eq!(refusal.kind, kind, "{refusal:?}");
    assert_eq!(refusal.subject.as_deref(), Some(subject), "{refusal:?}");
    assert!(
        refusal.diagnostics.iter().any(|d| d.code == code),
        "expected {code}: {refusal:?}"
    );
}

#[test]
fn eleven_field_package_with_both_bounds_is_accepted() {
    let request = request(fixture());
    let Value::Map(fields) =
        decode(&request.semantic_inputs[6].artifact.artifact.bytes).expect("package")
    else {
        panic!("package map")
    };
    assert_eq!(fields.len(), 11);
    let response = verifier::verify(request).expect("verification");
    let report = decode(&response.outputs[0].artifact.bytes).expect("report");
    assert_eq!(
        field(&report, "outcome"),
        &Value::Text("accepted".to_owned())
    );
}

#[test]
fn each_isolated_omission_is_refused() {
    assert_refused(
        with_package_bound(None),
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-missing",
        "semantic_bound",
    );
    assert_refused(
        with_embedded_bound(None),
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-missing",
        "semanticBound",
    );
}

#[test]
fn each_malformed_field_is_refused() {
    for value in [
        bound_value("", 1_048_584),
        bound_value("ambyte-tariff/2", -1),
        Value::Null,
    ] {
        assert_refused(
            with_package_bound(Some(value.clone())),
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-malformed",
            "semantic_bound",
        );
        assert_refused(
            with_embedded_bound(Some(value)),
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-malformed",
            "semanticBound",
        );
    }
}

#[test]
fn an_unsupported_tariff_in_either_field_is_refused() {
    let other = || Some(bound_value("ambyte-oracle-tariff/1", 1_048_584));
    assert_refused(
        with_embedded_bound(other()),
        K::UnsupportedSemantics,
        "echo.provider.unsupported-tariff",
        "semanticBound",
    );
    assert_refused(
        with_package_bound(other()),
        K::UnsupportedSemantics,
        "echo.provider.unsupported-tariff",
        "semantic_bound",
    );
}

#[test]
fn a_mismatch_in_either_field_is_refused() {
    for units in [1_048_583, 1_048_585] {
        assert_refused(
            with_embedded_bound(Some(bound_value("ambyte-tariff/2", units))),
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-mismatch-embedded",
            "semanticBound",
        );
        assert_refused(
            with_package_bound(Some(bound_value("ambyte-tariff/2", units))),
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-mismatch-package",
            "semantic_bound",
        );
    }
}
