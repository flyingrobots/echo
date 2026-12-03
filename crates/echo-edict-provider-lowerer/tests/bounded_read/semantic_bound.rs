// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Ruling C015 Table 56e, the lowerer column, through the provider lowering
//! request: one fault per row, each with its row number.
//!
//! Baseline ("inside", row 1): the captured `node-atom-read` request, whose
//! target IR is the compiler's emission at `E` with `semanticBound` =
//! `{ tariff: "ambyte-tariff/2", units: 1,048,584 }` (C008 Tables 54 and 55).
//! "Outside" is the compiler-authored two-read `pair` program (D3, D4). Each
//! mutation re-identifies the target IR, as `change_target` does, so no
//! refusal is an artifact-binding mismatch. The lowerer sees only the
//! embedded field, so rows 4, 5, 8 and 10 give it the row-1 input and the
//! row-1 outcome; the graph rows (14 to 16, 19) are in the verifier crate's
//! tests, which hold the retained graph-read requests.

use super::{change_target, effect_catalog_request, field, fixture, mutate, PACKAGE};
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode,
    CanonicalValueV1 as Value,
};
use echo_edict_provider_lowerer::{
    lower, LoweringRequestV1, ProviderRefusalKind as K, ProviderRefusalV1,
};

/// C008 "In the package": the 50-byte top-level entry for `U` = 1,048,584.
const PACKAGE_ENTRY: &str = "6e73656d616e7469635f626f756e64\
                             a265756e6974731a00100008667461726966666f616d627974652d7461726966662f32";

/// `U` of the retained program: C008 Table 54, `(5 + 1 × 1,048,576) + 2 + 1`.
const RETAINED_U: i128 = 1_048_584;

fn bound_value(tariff: Value, units: Value) -> Value {
    Value::Map(vec![
        (Value::Text("units".to_owned()), units),
        (Value::Text("tariff".to_owned()), tariff),
    ])
}

fn supported(units: i128) -> Value {
    bound_value(
        Value::Text("ambyte-tariff/2".to_owned()),
        Value::Integer(units),
    )
}

fn set_bound_in(intent: &mut Value, value: Option<Value>) {
    let Value::Map(entries) = intent else {
        panic!("intent map")
    };
    entries.retain(|(key, _)| key != &Value::Text("semanticBound".to_owned()));
    if let Some(value) = value {
        entries.push((Value::Text("semanticBound".to_owned()), value));
    }
}

fn set_bound(request: &mut LoweringRequestV1, value: Option<Value>) {
    change_target(request, |intent| set_bound_in(intent, value));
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

fn lowered_fields(request: LoweringRequestV1) -> Vec<(Value, Value)> {
    let output = lower(request).expect("the request lowers");
    assert_eq!(output.outputs[0].artifact.domain, PACKAGE);
    let Value::Map(fields) = decode(&output.outputs[0].artifact.bytes).expect("package") else {
        panic!("package map")
    };
    fields
}

/// Issue #1052 Test Plan, first test; Table 56e row 1 (and rows 4, 5, 8 and
/// 10, whose lowerer input is this one). C006 Table 29's ten fields plus
/// `semantic_bound`, the 50-byte entry of C008, the same bytes twice.
#[test]
fn lowered_package_carries_semantic_bound() {
    let first = lower(fixture()).expect("the compiler's request lowers");
    let second = lower(fixture()).expect("lowering repeats");
    assert_eq!(first.outputs, second.outputs);
    let bytes = &first.outputs[0].artifact.bytes;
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
        &supported(RETAINED_U)
    );
}

/// Rows 2 and 6: inside the domain without the embedded field (the lowerer
/// cannot see the top-level one) is refused at step 7.
#[test]
fn row_2_and_6_inside_without_the_embedded_bound_is_missing() {
    let mut request = fixture();
    set_bound(&mut request, None);
    assert_refusal(
        &refused(request),
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-missing",
        "semanticBound",
    );
}

/// Row 3: a malformed embedded field is refused at step 3.
#[test]
fn row_3_malformed_embedded_bound_is_refused() {
    let tariff = || Value::Text("ambyte-tariff/2".to_owned());
    for (name, value) in [
        ("null", Value::Null),
        ("not a map", Value::Integer(RETAINED_U)),
        (
            "empty tariff",
            bound_value(Value::Text(String::new()), Value::Integer(RETAINED_U)),
        ),
        (
            "tariff not text",
            bound_value(Value::Integer(2), Value::Integer(RETAINED_U)),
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
                (Value::Text("units".to_owned()), Value::Integer(RETAINED_U)),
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

/// Row 7: a well-formed embedded field naming another tariff is refused at
/// step 5. `ambyte-oracle-tariff/1` is C008's named unsupported tariff.
#[test]
fn row_7_unsupported_embedded_tariff_is_refused() {
    let mut request = fixture();
    set_bound(
        &mut request,
        Some(bound_value(
            Value::Text("ambyte-oracle-tariff/1".to_owned()),
            Value::Integer(RETAINED_U),
        )),
    );
    assert_refusal(
        &refused(request),
        K::UnsupportedSemantics,
        "echo.provider.unsupported-tariff",
        "semanticBound",
    );
}

/// Row 9: embedded `units` one off in each direction (issue #1052 Test Plan
/// edges) is refused at step 9.
#[test]
fn row_9_embedded_units_wrong_is_a_mismatch() {
    for units in [RETAINED_U - 1, RETAINED_U + 1] {
        let mut request = fixture();
        set_bound(&mut request, Some(supported(units)));
        assert_refusal(
            &refused(request),
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-mismatch",
            "semanticBound",
        );
    }
}

/// Row 12: the two-read program is outside the domain and carries no field;
/// the lowerer accepts it and writes no `semantic_bound` (step 6; rule 6).
/// `compiler_authored_pair_keeps_independent_read_producers_and_ordered_guards`
/// keeps its relation checks.
#[test]
fn row_12_outside_without_fields_lowers_without_a_bound() {
    let fields = lowered_fields(super::outside());
    assert_eq!(fields.len(), 10, "the ten fields of C006 Table 29");
    assert!(!fields
        .iter()
        .any(|(key, _)| key == &Value::Text("semantic_bound".to_owned())));
}

/// Row 13: the same program carrying a well-formed, supported field is
/// refused at step 6.
#[test]
fn row_13_outside_with_a_field_is_an_unsupported_construct() {
    let mut request = super::outside();
    set_bound(&mut request, Some(supported(RETAINED_U)));
    assert_refusal(
        &refused(request),
        K::UnsupportedSemantics,
        "echo.provider.semantic-bound-unsupported-construct",
        "semanticBound",
    );
}

/// Replaces the `max` of the read type `jedit.text@1.FactBytes` in the Core
/// artifact and re-pins it: the request's Core reference and the target IR's
/// `sourceCore` are recomputed, so the refusal is not a pin mismatch.
fn with_read_maximum(request: &mut LoweringRequestV1, max: i128) {
    let mut core = decode(&request.core.artifact.bytes).expect("Core artifact");
    mutate(&mut core, "types", |types| {
        mutate(types, "jedit.text@1.FactBytes", |ty| {
            mutate(ty, "max", |value| *value = Value::Integer(max));
        });
    });
    request.core = super::bound(
        "jedit.text.replace_range@1",
        "edict.core.module/v1",
        encode(&core).expect("changed Core"),
    );
    let reference = Value::Map(vec![
        (
            Value::Text("id".to_owned()),
            Value::Text(request.core.reference.coordinate.clone()),
        ),
        (
            Value::Text("digest".to_owned()),
            Value::Array(vec![
                Value::Text("sha256".to_owned()),
                Value::Bytes(request.core.reference.digest.bytes.clone()),
            ]),
        ),
    ]);
    let target = &mut request.semantic_inputs[5].artifact;
    let mut value = decode(&target.artifact.bytes).expect("target IR");
    mutate(&mut value, "semanticClosure", |closure| {
        mutate(closure, "sourceCore", |source| *source = reference);
    });
    *target = super::bound(
        "echo.span-ir/v2",
        "edict.target-ir.artifact/v1",
        encode(&value).expect("re-pinned target IR"),
    );
}

/// Rows 17 and 18: a read maximum of 0 or 67,108,865 (outside D3's range,
/// C015 rule 2) is the route's existing validity refusal at step 4, with the
/// embedded field absent or present and well formed.
#[test]
fn row_17_and_18_read_maximum_out_of_range_is_invalid() {
    for (row, base) in [
        (17, fixture as fn() -> LoweringRequestV1),
        (18, super::pair),
    ] {
        for max in [0, 67_108_865] {
            for embedded in [None, Some(supported(RETAINED_U))] {
                let mut request = base();
                with_read_maximum(&mut request, max);
                set_bound(&mut request, embedded.clone());
                let refusal = refused(request);
                assert_eq!(refusal.kind, K::InvalidSemanticArtifact, "row {row}");
                assert_eq!(
                    refusal.subject.as_deref(),
                    Some("compiler-produced-bounded-read"),
                    "row {row}, max {max}: {refusal:?}"
                );
                assert!(
                    refusal
                        .diagnostics
                        .iter()
                        .any(|d| d.code == "echo.provider.invalid-semantic-artifact"),
                    "row {row}: {refusal:?}"
                );
            }
        }
    }
}

/// Rule 11: an effect intent under `echo.dpo@1` carrying the field, whatever
/// its value, is refused as unexpected. The control without the field fails
/// for its own reason (effect body lowering of this read program).
#[test]
fn rule_11_semantic_bound_in_an_echo_dpo_1_effect_intent_is_unexpected() {
    let fixture_config = decode(
        &hex::decode(include_str!("../fixtures/current-effect-wire/configuration.hex").trim())
            .expect("catalog fixture"),
    )
    .expect("canonical configuration");
    let Value::Bytes(catalog) = field(&fixture_config, "intrinsicCatalog") else {
        panic!("catalog bytes")
    };
    for value in [supported(RETAINED_U), Value::Null] {
        let mut with = effect_catalog_request(Some(catalog.clone()));
        set_bound(&mut with, Some(value));
        assert_refusal(
            &refused(with),
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-unexpected",
            "semanticBound",
        );
    }
    let control = refused(effect_catalog_request(Some(catalog.clone())));
    assert!(!control
        .diagnostics
        .iter()
        .any(|d| d.code.starts_with("echo.provider.semantic-bound")));
}

/// Rule 11: an effect intent under `echo.dpo@2` carrying the field is refused
/// as unexpected; a non-effect configuration under `echo.dpo@2` gets the
/// router's refusal first, with or without the field.
#[test]
fn rule_11_semantic_bound_under_echo_dpo_2() {
    let profile = include_bytes!("../../resources/target-profile.echo-dpo-2.cbor").to_vec();
    let catalog = include_bytes!(
        "../../../../schemas/edict-provider/generated/v1/resources/resource.target-intrinsics-3.cbor"
    )
    .to_vec();
    let mut effect = effect_catalog_request(Some(catalog));
    effect.target_profile = super::bound("echo.dpo@2", "edict.target-profile/v1", profile.clone());
    let control = refused(effect.clone());
    assert!(
        !control
            .diagnostics
            .iter()
            .any(|d| d.code.starts_with("echo.provider.semantic-bound")),
        "{control:?}"
    );
    assert_ne!(control.subject.as_deref(), Some("effect-target-resources"));
    set_bound(&mut effect, Some(supported(RETAINED_U)));
    assert_refusal(
        &refused(effect),
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-unexpected",
        "semanticBound",
    );

    let mut read = fixture();
    read.target_profile = super::bound("echo.dpo@2", "edict.target-profile/v1", profile);
    let with = refused(read.clone());
    set_bound(&mut read, None);
    let without = refused(read);
    assert_eq!(with, without, "the router refuses before intent lowering");
    assert!(!with
        .diagnostics
        .iter()
        .any(|d| d.code.starts_with("echo.provider.semantic-bound")));
}

/// C015 rule 4 step 1 precedes step 3: a Core whose `apiVersion` is wrong
/// together with a malformed embedded field gives the Core refusal, the same
/// as the Core fault alone.
#[test]
fn core_fault_precedes_a_malformed_embedded_field() {
    let with_core_fault = |bound: Option<Value>| {
        let mut request = fixture();
        set_bound(&mut request, bound);
        let mut core = decode(&request.core.artifact.bytes).expect("Core");
        mutate(&mut core, "apiVersion", |value| {
            *value = Value::Text("edict.core/v0".to_owned());
        });
        request.core = super::bound(
            "jedit.text.replace_range@1",
            "edict.core.module/v1",
            encode(&core).expect("Core"),
        );
        refused(request)
    };
    let control = with_core_fault(Some(supported(RETAINED_U)));
    assert_eq!(with_core_fault(Some(Value::Null)), control);
    assert!(!control
        .diagnostics
        .iter()
        .any(|d| d.code.starts_with("echo.provider.semantic-bound")));
}

/// The lowerer's step 1 is the request envelope: a configuration with an
/// unknown key, together with a malformed embedded field, gives the same
/// refusal as the configuration fault alone.
#[test]
fn configuration_fault_precedes_a_malformed_embedded_field() {
    let with_unknown_key = |bound: Option<Value>| {
        let mut request = fixture();
        set_bound(&mut request, bound);
        let artifact = &mut request.semantic_inputs[4].artifact;
        let mut configuration = decode(&artifact.artifact.bytes).expect("configuration");
        let Value::Map(entries) = &mut configuration else {
            panic!("configuration map")
        };
        entries.push((Value::Text("unknownField".to_owned()), Value::Integer(0)));
        *artifact = super::bound(
            &artifact.reference.coordinate,
            &artifact.artifact.domain,
            encode(&configuration).expect("configuration"),
        );
        refused(request)
    };
    let control = with_unknown_key(Some(supported(RETAINED_U)));
    assert_eq!(with_unknown_key(Some(Value::Null)), control);
    assert!(!control
        .diagnostics
        .iter()
        .any(|d| d.code.starts_with("echo.provider.semantic-bound")));
}
