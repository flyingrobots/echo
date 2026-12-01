// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lowering rows of ruling C008 Table 56 (as amended by A1), one isolated
//! mutation of the compiler's request per row.
//!
//! Baseline: the captured `node-atom-read` request, whose target IR is the
//! compiler's emission with `semanticBound` = `{ tariff: "ambyte-tariff/2",
//! units: 1,048,584 }` (C008 Tables 54 and 55). Its configuration declares no
//! `graphReads`, so it requires the field. Each mutation re-identifies only the
//! target IR, as `change_target` does, so the refusal comes from the bound
//! checks and not from an artifact binding.

use super::{change_target, effect_catalog_request, field, fixture, mutate, PACKAGE};
use echo_edict_canonical::{decode_canonical_cbor_v1 as decode, CanonicalValueV1 as Value};
use echo_edict_provider_lowerer::{
    lower, LoweringRequestV1, ProviderRefusalKind as K, ProviderRefusalV1,
};

/// C008 "In the package": the 50-byte top-level entry for `U` = 1,048,584.
const PACKAGE_ENTRY: &str = "6e73656d616e7469635f626f756e64\
                             a265756e6974731a00100008667461726966666f616d627974652d7461726966662f32";

fn bound_value(tariff: Value, units: Value) -> Value {
    Value::Map(vec![
        (Value::Text("units".to_owned()), units),
        (Value::Text("tariff".to_owned()), tariff),
    ])
}

fn set_bound(request: &mut LoweringRequestV1, value: Option<Value>) {
    change_target(request, |intent| {
        let Value::Map(entries) = intent else {
            panic!("intent map")
        };
        entries.retain(|(key, _)| key != &Value::Text("semanticBound".to_owned()));
        if let Some(value) = value {
            entries.push((Value::Text("semanticBound".to_owned()), value));
        }
    });
}

fn refused(request: LoweringRequestV1) -> ProviderRefusalV1 {
    lower(request).expect_err("the lowerer refuses")
}

fn assert_refusal(refusal: &ProviderRefusalV1, kind: K, code: &str, subject: &str) {
    assert_eq!(refusal.kind, kind, "{refusal:?}");
    assert_eq!(refusal.subject.as_deref(), Some(subject), "{refusal:?}");
    assert!(
        refusal.diagnostics.iter().any(|d| d.code == code),
        "expected {code}: {refusal:?}"
    );
}

/// Issue #1052 Test Plan, first test; C006 Table 29 plus `semantic_bound`.
#[test]
fn lowered_package_carries_semantic_bound() {
    let first = lower(fixture()).expect("the compiler's request lowers");
    let second = lower(fixture()).expect("lowering repeats");
    assert_eq!(first.outputs, second.outputs);
    let bytes = &first.outputs[0].artifact.bytes;
    assert_eq!(first.outputs[0].artifact.domain, PACKAGE);
    let Value::Map(fields) = decode(bytes).expect("canonical package") else {
        panic!("package map")
    };
    assert_eq!(
        fields.len(),
        11,
        "ten fields of Table 29 and semantic_bound"
    );
    assert!(hex::encode(bytes).contains(PACKAGE_ENTRY));
    assert_eq!(
        field(&Value::Map(fields), "semantic_bound"),
        &bound_value(
            Value::Text("ambyte-tariff/2".to_owned()),
            Value::Integer(1_048_584)
        )
    );
}

#[test]
fn semantic_bound_missing_is_refused() {
    let mut request = fixture();
    set_bound(&mut request, None);
    assert_refusal(
        &refused(request),
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-missing",
        "semanticBound",
    );
}

#[test]
fn malformed_semantic_bound_is_refused() {
    let tariff = || Value::Text("ambyte-tariff/2".to_owned());
    for (name, value) in [
        ("not a map", Value::Integer(1_048_584)),
        (
            "empty tariff",
            bound_value(Value::Text(String::new()), Value::Integer(1_048_584)),
        ),
        (
            "tariff not text",
            bound_value(Value::Integer(2), Value::Integer(1_048_584)),
        ),
        ("units negative", bound_value(tariff(), Value::Integer(-1))),
        (
            "units as text",
            bound_value(tariff(), Value::Text("1048584".to_owned())),
        ),
        (
            "missing units",
            Value::Map(vec![(Value::Text("tariff".to_owned()), tariff())]),
        ),
        (
            "extra key",
            Value::Map(vec![
                (Value::Text("units".to_owned()), Value::Integer(1_048_584)),
                (Value::Text("extra".to_owned()), Value::Null),
                (Value::Text("tariff".to_owned()), tariff()),
            ]),
        ),
    ] {
        let mut request = fixture();
        set_bound(&mut request, Some(value));
        let refusal = refused(request);
        assert!(
            refusal
                .diagnostics
                .iter()
                .any(|d| d.code == "echo.provider.semantic-bound-malformed"),
            "{name}: {refusal:?}"
        );
        assert_refusal(
            &refusal,
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-malformed",
            "semanticBound",
        );
    }
}

/// `ambyte-oracle-tariff/1` is C008's named unsupported tariff.
#[test]
fn unsupported_tariff_is_refused() {
    let mut request = fixture();
    set_bound(
        &mut request,
        Some(bound_value(
            Value::Text("ambyte-oracle-tariff/1".to_owned()),
            Value::Integer(1_048_584),
        )),
    );
    assert_refusal(
        &refused(request),
        K::UnsupportedSemantics,
        "echo.provider.unsupported-tariff",
        "semanticBound",
    );
}

/// Table 56: a mismatch in `units` (one off in each direction, C008 Test Plan
/// edges) or in the `tariff` text is `semantic-bound-mismatch`. With one
/// supported tariff, a different tariff text fails at tariff support first.
#[test]
fn semantic_bound_mismatch_is_refused() {
    for units in [1_048_583, 1_048_585] {
        let mut request = fixture();
        set_bound(
            &mut request,
            Some(bound_value(
                Value::Text("ambyte-tariff/2".to_owned()),
                Value::Integer(units),
            )),
        );
        assert_refusal(
            &refused(request),
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-mismatch",
            "semanticBound",
        );
    }
}

/// C008 D6 and its Test Plan ("an `executionOrder` that ... orders it before
/// the read"): outside the domain, so the lowerer's calculation refuses it as
/// `UnsupportedConstruct` before any comparison.
#[test]
fn computation_failure_is_refused_as_unsupported_construct() {
    let mut request = fixture();
    change_target(&mut request, |intent| {
        mutate(intent, "executionOrder", |order| {
            let Value::Array(entries) = order else {
                panic!("order")
            };
            entries.reverse();
        });
    });
    assert_refusal(
        &refused(request),
        K::UnsupportedSemantics,
        "echo.provider.semantic-bound-unsupported-construct",
        "semanticBound",
    );
}

/// Table 56 "forbids the field": an intent of another kind. The effect
/// configuration's control fails for its own reason; with the field the
/// refusal is the bound's.
#[test]
fn semantic_bound_in_an_effect_intent_is_refused() {
    let fixture_config = decode(
        &hex::decode(include_str!("../fixtures/current-effect-wire/configuration.hex").trim())
            .expect("catalog fixture"),
    )
    .expect("canonical configuration");
    let Value::Bytes(catalog) = field(&fixture_config, "intrinsicCatalog") else {
        panic!("catalog bytes")
    };
    let mut with = effect_catalog_request(Some(catalog.clone()));
    set_bound(
        &mut with,
        Some(bound_value(
            Value::Text("ambyte-tariff/2".to_owned()),
            Value::Integer(1_048_584),
        )),
    );
    let with = refused(with);
    assert_refusal(
        &with,
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-unexpected",
        "semanticBound",
    );
    let control = refused(effect_catalog_request(Some(catalog.clone())));
    assert!(!control
        .diagnostics
        .iter()
        .any(|d| d.code.starts_with("echo.provider.semantic-bound")));
}

/// Table 56 "forbids the field": every intent under `echo.dpo@2`.
#[test]
fn semantic_bound_under_echo_dpo_2_is_refused() {
    let profile = include_bytes!("../../resources/target-profile.echo-dpo-2.cbor").to_vec();
    let mut request = fixture();
    request.target_profile = super::bound("echo.dpo@2", "edict.target-profile/v1", profile);
    assert_refusal(
        &refused(request.clone()),
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-unexpected",
        "semanticBound",
    );
    set_bound(&mut request, None);
    let control = refused(request);
    assert!(!control
        .diagnostics
        .iter()
        .any(|d| d.code.starts_with("echo.provider.semantic-bound")));
}
