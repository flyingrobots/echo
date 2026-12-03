// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Ruling C015 Table 56e, the verifier column through the verification
//! request, and the lowerer's graph-read rows (14 to 16, 19) through the
//! lowering request. One fault per row, each named by its row number.
//!
//! "Inside" is the retained `node-atom-read` program (its target IR is the
//! compiler's emission at `E`, with `U` = 1,048,584); "outside" is the
//! two-read `pair`; "graph" is each retained public graph-read package
//! (`edge`, `closure`). Every mutation re-identifies what it changes
//! (`changed_target`, `change_package`, `rebind_core`), so no refusal is a
//! pin mismatch and each boundary is reached on its own.

use super::{
    bound, change_package, changed_target_named, field, fixture, mutate, outside, request,
    transport,
};
use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode,
    CanonicalValueV1 as Value,
};
use echo_edict_provider_lowerer::{lower, LoweringRequestV1};
use echo_edict_provider_verifier as verifier;
use verifier::ProviderRefusalKind as K;

/// `U` of the retained program: C008 Table 54, `(5 + 1 × 1,048,576) + 2 + 1`.
const RETAINED_U: i128 = 1_048_584;

fn bound_value(tariff: &str, units: Value) -> Value {
    Value::Map(vec![
        (Value::Text("units".to_owned()), units),
        (
            Value::Text("tariff".to_owned()),
            Value::Text(tariff.to_owned()),
        ),
    ])
}

pub(super) fn supported(units: i128) -> Value {
    bound_value("ambyte-tariff/2", Value::Integer(units))
}

pub(super) fn set_field(map: &mut Value, key: &str, value: Option<Value>) {
    let Value::Map(entries) = map else {
        panic!("map")
    };
    entries.retain(|(name, _)| name != &Value::Text(key.to_owned()));
    if let Some(value) = value {
        entries.push((Value::Text(key.to_owned()), value));
    }
}

/// Sets the embedded field of the single intent `name` and the package's
/// top-level field, each re-pinned.
fn with_fields(
    request: &mut verifier::VerificationRequestV1,
    name: &str,
    embedded: Option<Value>,
    top_level: Option<Value>,
) {
    changed_target_named(request, name, |intent| {
        set_field(intent, "semanticBound", embedded);
    });
    change_package(request, |package| {
        set_field(package, "semantic_bound", top_level);
    });
}

fn inside(embedded: Option<Value>, top_level: Option<Value>) -> verifier::VerificationRequestV1 {
    let mut request = request(fixture());
    with_fields(&mut request, "replaceRange", embedded, top_level);
    request
}

fn refused(request: verifier::VerificationRequestV1) -> verifier::ProviderRefusalV1 {
    verifier::verify(request).expect_err("the verifier refuses")
}

fn assert_refusal(refusal: &verifier::ProviderRefusalV1, kind: K, code: &str, subject: &str) {
    assert_eq!(refusal.kind, kind, "{refusal:?}");
    assert_eq!(refusal.subject.as_deref(), Some(subject), "{refusal:?}");
    assert!(
        refusal.diagnostics.iter().any(|d| d.code == code),
        "expected {code}: {refusal:?}"
    );
}

fn outcome(request: verifier::VerificationRequestV1) -> (String, Vec<String>) {
    let response = verifier::verify(request).expect("a verifier report");
    let report = decode(&response.outputs[0].artifact.bytes).expect("report");
    let Value::Text(outcome) = field(&report, "outcome") else {
        panic!("outcome")
    };
    (
        outcome.clone(),
        response.diagnostics.into_iter().map(|d| d.code).collect(),
    )
}

fn assert_accepted(request: verifier::VerificationRequestV1) {
    assert_eq!(outcome(request), ("accepted".to_owned(), Vec::new()));
}

fn assert_relation_rejected(request: verifier::VerificationRequestV1) {
    assert_eq!(
        outcome(request),
        (
            "rejected".to_owned(),
            vec!["echo.verifier.bounded-read-relation-mismatch".to_owned()]
        )
    );
}

/// Row 1: the lowerer's eleven-field package is accepted.
#[test]
fn row_1_inside_with_both_fields_equal_is_accepted() {
    let request = request(fixture());
    let package = decode(&request.semantic_inputs[6].artifact.artifact.bytes).expect("package");
    assert_eq!(field(&package, "semantic_bound"), &supported(RETAINED_U));
    assert_accepted(request);
}

/// `verify_reporting_bound` is the one verification path: it returns the
/// bound `verify` recomputed (C008 Table 54) next to the same result, and none
/// for a read outside the bound's domain.
#[test]
fn reporting_bound_is_the_bound_verify_recomputed() {
    let inside = request(fixture());
    let (result, bound) = verifier::verify_reporting_bound(inside.clone());
    assert_eq!(result, verifier::verify(inside));
    assert_eq!(
        bound,
        Some(verifier::RecomputedBoundV1 {
            tariff: "ambyte-tariff/2",
            units: u64::try_from(RETAINED_U).expect("U fits"),
        })
    );
    let (result, bound) = verifier::verify_reporting_bound(request(outside()));
    assert!(result.is_ok());
    assert_eq!(bound, None, "outside the domain no bound is compared");
    let (result, bound) = verifier::verify_reporting_bound(inside_wrong());
    assert!(result.is_err());
    assert_eq!(bound, None, "a refused package reports no bound");
}

/// A refusal reports no bound, even when the bound was recomputed before a
/// response-limit check refused the result.
#[test]
fn a_refused_result_reports_no_bound() {
    let mut no_output = request(fixture());
    no_output.limits.max_output_count = 0;
    let mut no_bytes = request(fixture());
    no_bytes.limits.max_total_response_bytes = 1;
    for request in [no_output, no_bytes] {
        let (result, bound) = verifier::verify_reporting_bound(request);
        assert!(result.is_err());
        assert_eq!(bound, None);
    }
}

fn inside_wrong() -> verifier::VerificationRequestV1 {
    inside(
        Some(supported(RETAINED_U - 1)),
        Some(supported(RETAINED_U - 1)),
    )
}

/// Row 2: inside without either field (step 7).
#[test]
fn row_2_inside_without_either_field_is_missing() {
    assert_refusal(
        &refused(inside(None, None)),
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-missing",
        "semanticBound",
    );
}

/// Rows 3 and 4: a malformed field, embedded or top-level (step 3).
#[test]
fn row_3_and_4_malformed_fields_are_refused() {
    for malformed in [
        Value::Null,
        bound_value("", Value::Integer(RETAINED_U)),
        bound_value("ambyte-tariff/2", Value::Integer(-1)),
        bound_value("ambyte-tariff/2", Value::Text("1048584".to_owned())),
    ] {
        assert_refusal(
            &refused(inside(Some(malformed.clone()), Some(supported(RETAINED_U)))),
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-malformed",
            "semanticBound",
        );
        assert_refusal(
            &refused(inside(Some(supported(RETAINED_U)), Some(malformed))),
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-malformed",
            "semantic_bound",
        );
    }
}

/// Rows 5 and 6: exactly one field present names the absent one (step 3).
#[test]
fn row_5_and_6_one_field_absent_is_missing() {
    assert_refusal(
        &refused(inside(Some(supported(RETAINED_U)), None)),
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-missing",
        "semantic_bound",
    );
    assert_refusal(
        &refused(inside(None, Some(supported(RETAINED_U)))),
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-missing",
        "semanticBound",
    );
}

/// Rows 7 and 8: a well-formed field naming another tariff (step 5).
#[test]
fn row_7_and_8_unsupported_tariffs_are_refused() {
    let other = || bound_value("ambyte-oracle-tariff/1", Value::Integer(RETAINED_U));
    assert_refusal(
        &refused(inside(Some(other()), Some(supported(RETAINED_U)))),
        K::UnsupportedSemantics,
        "echo.provider.unsupported-tariff",
        "semanticBound",
    );
    assert_refusal(
        &refused(inside(Some(supported(RETAINED_U)), Some(other()))),
        K::UnsupportedSemantics,
        "echo.provider.unsupported-tariff",
        "semantic_bound",
    );
}

/// Rows 9 and 10: `units` one off in each direction (step 9).
#[test]
fn row_9_and_10_wrong_units_are_mismatches() {
    for units in [RETAINED_U - 1, RETAINED_U + 1] {
        assert_refusal(
            &refused(inside(Some(supported(units)), Some(supported(RETAINED_U)))),
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-mismatch-embedded",
            "semanticBound",
        );
        assert_refusal(
            &refused(inside(Some(supported(RETAINED_U)), Some(supported(units)))),
            K::InvalidSemanticArtifact,
            "echo.provider.semantic-bound-mismatch-package",
            "semantic_bound",
        );
    }
}

/// Row 12: outside the domain with neither field is accepted (step 6);
/// `independent_verifier_accepts_single_and_pair_and_binds_exact_report_subjects`
/// keeps its report checks.
#[test]
fn row_12_outside_without_fields_is_accepted() {
    let request = request(outside());
    let package = decode(&request.semantic_inputs[6].artifact.artifact.bytes).expect("package");
    let Value::Map(fields) = &package else {
        panic!("package")
    };
    assert_eq!(fields.len(), 10);
    assert_accepted(request);
}

/// Row 13: outside the domain with both fields is refused (step 6).
#[test]
fn row_13_outside_with_fields_is_an_unsupported_construct() {
    let mut request = request(outside());
    with_fields(
        &mut request,
        "replaceRange",
        Some(supported(RETAINED_U)),
        Some(supported(RETAINED_U)),
    );
    assert_refusal(
        &refused(request),
        K::UnsupportedSemantics,
        "echo.provider.semantic-bound-unsupported-construct",
        "program",
    );
}

fn graph_programs() -> [(&'static str, LoweringRequestV1); 2] {
    [
        (
            "readEdges",
            super::graph_reads::lowering_request(super::graph_reads::EDGE_PACKAGE),
        ),
        (
            "readClosure",
            super::graph_reads::lowering_request(super::graph_reads::CLOSURE_PACKAGE),
        ),
    ]
}

/// Sets `semanticBound` in the lowering request's target IR intent `name`.
fn lowering_with_embedded(
    mut request: LoweringRequestV1,
    name: &str,
    value: Value,
) -> LoweringRequestV1 {
    let artifact = &mut request.semantic_inputs[5].artifact;
    let mut target = decode(&artifact.artifact.bytes).expect("target IR");
    mutate(&mut target, "intents", |intents| {
        mutate(intents, name, |intent| {
            set_field(intent, "semanticBound", Some(value));
        });
    });
    *artifact = bound(
        &artifact.reference.coordinate,
        &artifact.artifact.domain,
        encode(&target).expect("target IR"),
    );
    request
}

/// Row 14: a graph read with neither field is accepted by the lowerer and
/// the verifier (step 2); the lowerer writes no `semantic_bound`.
#[test]
fn row_14_graph_read_without_fields_is_accepted() {
    for (name, lowering) in graph_programs() {
        let output = lower(lowering.clone()).expect("the graph read lowers");
        let Value::Map(fields) = decode(&output.outputs[0].artifact.bytes).expect("package") else {
            panic!("package")
        };
        assert_eq!(fields.len(), 10, "{name}");
        assert_accepted(request(lowering));
    }
}

/// Row 15: a graph read with the embedded field, whatever its value, is
/// refused by the lowerer and by the verifier (step 2).
#[test]
fn row_15_graph_read_with_the_embedded_field_is_unexpected() {
    for (name, lowering) in graph_programs() {
        for value in [supported(RETAINED_U), Value::Null] {
            let refusal = lower(lowering_with_embedded(
                lowering.clone(),
                name,
                value.clone(),
            ))
            .expect_err("the lowerer refuses");
            assert_eq!(
                refusal.kind,
                echo_edict_provider_lowerer::ProviderRefusalKind::InvalidSemanticArtifact,
                "{name}"
            );
            assert_eq!(refusal.subject.as_deref(), Some("semanticBound"), "{name}");
            assert!(refusal
                .diagnostics
                .iter()
                .any(|d| d.code == "echo.provider.semantic-bound-unexpected"));

            let mut verification = request(lowering.clone());
            with_fields(&mut verification, name, Some(value), None);
            assert_refusal(
                &refused(verification),
                K::InvalidSemanticArtifact,
                "echo.provider.semantic-bound-unexpected",
                "semanticBound",
            );
        }
    }
}

/// Row 16: a graph read with the top-level field, whatever its value, is
/// refused by the verifier (step 2). The lowerer cannot see that field: its
/// input is row 14's, which it accepts.
#[test]
fn row_16_graph_read_with_the_top_level_field_is_unexpected() {
    for (name, lowering) in graph_programs() {
        for value in [supported(RETAINED_U), Value::Null] {
            let mut verification = request(lowering.clone());
            with_fields(&mut verification, name, None, Some(value));
            assert_refusal(
                &refused(verification),
                K::InvalidSemanticArtifact,
                "echo.provider.semantic-bound-unexpected",
                "semantic_bound",
            );
        }
    }
}

/// Replaces the `max` of the read type in the Core artifact and re-pins the
/// Core everywhere the verification request and the package name it.
fn rebind_core(request: &mut verifier::VerificationRequestV1, read_type: &str, max: i128) {
    let mut core = decode(&request.core.artifact.bytes).expect("Core");
    mutate(&mut core, "types", |types| {
        mutate(types, read_type, |ty| {
            mutate(ty, "max", |value| *value = Value::Integer(max));
        });
    });
    let bytes = encode(&core).expect("Core bytes");
    request.core = transport(bound(
        &request.core.reference.coordinate,
        "edict.core.module/v1",
        bytes.clone(),
    ));
    let identity = request.core.reference.digest.bytes.clone();
    let reference = Value::Map(vec![
        (
            Value::Text("id".to_owned()),
            Value::Text(request.core.reference.coordinate.clone()),
        ),
        (
            Value::Text("digest".to_owned()),
            Value::Array(vec![
                Value::Text("sha256".to_owned()),
                Value::Bytes(identity.clone()),
            ]),
        ),
    ]);
    let mut target = decode(&request.target_ir.artifact.bytes).expect("target IR");
    mutate(&mut target, "semanticClosure", |closure| {
        mutate(closure, "sourceCore", |source| *source = reference);
    });
    super::bind_target(request, &target);
    change_package(request, |package| {
        mutate(package, "semantic_closure", |closure| {
            for key in ["core_identity", "canonical_meaning_identity"] {
                mutate(closure, key, |value| {
                    *value = Value::Bytes(identity.clone());
                });
            }
        });
        mutate(package, "program", |program| {
            let Value::Bytes(encoded) = program else {
                panic!("program bytes")
            };
            let mut body = decode(encoded).expect("program");
            mutate(&mut body, "core_artifact", |value| {
                *value = Value::Bytes(bytes);
            });
            *program = Value::Bytes(encode(&body).expect("program"));
        });
    });
}

/// Rows 17 and 18: a read maximum of 0 or 67,108,865 (outside D3's range) is
/// the relation audit's existing `rejected` report (step 4), with neither
/// field or with both well formed.
#[test]
fn row_17_and_18_read_maximum_out_of_range_is_rejected() {
    for source in [fixture as fn() -> LoweringRequestV1, outside] {
        for max in [0, 67_108_865] {
            for fields in [None, Some(supported(RETAINED_U))] {
                let mut verification = request(source());
                with_fields(
                    &mut verification,
                    "replaceRange",
                    fields.clone(),
                    fields.clone(),
                );
                rebind_core(&mut verification, "jedit.text@1.FactBytes", max);
                assert_relation_rejected(verification);
            }
        }
    }
}

/// Control for rows 17 and 18: re-pinning the Core with its own maximum
/// (1,048,576) keeps row 1's acceptance, so the refusal is the range.
#[test]
fn row_17_control_in_range_maximum_is_accepted() {
    let mut verification = request(fixture());
    rebind_core(&mut verification, "jedit.text@1.FactBytes", 1_048_576);
    assert_accepted(verification);
}

/// A malformed top-level field on a graph read is the unexpected refusal, not
/// the malformed one (step 2 precedes step 3).
#[test]
fn graph_read_presence_precedes_structure() {
    let (name, lowering) = graph_programs().into_iter().next().expect("edge");
    let mut verification = request(lowering);
    with_fields(&mut verification, name, None, Some(Value::Integer(1)));
    assert_refusal(
        &refused(verification),
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-unexpected",
        "semantic_bound",
    );
}

/// Worked combined fault of C015: read maximum 67,108,865 with the embedded
/// field and no top-level field is step 3's `semantic_bound` missing, before
/// the relation audit (step 4).
#[test]
fn out_of_range_maximum_with_one_field_is_missing_first() {
    let mut verification = request(fixture());
    with_fields(
        &mut verification,
        "replaceRange",
        Some(supported(RETAINED_U)),
        None,
    );
    rebind_core(&mut verification, "jedit.text@1.FactBytes", 67_108_865);
    assert_refusal(
        &refused(verification),
        K::InvalidSemanticArtifact,
        "echo.provider.semantic-bound-missing",
        "semantic_bound",
    );
}

/// C015 rule 4 step 1 precedes steps 2 and 3 (Table 56e's combined-fault
/// rule): a wrong outer `package_kind` together with a malformed top-level
/// `semantic_bound` gives the envelope outcome, the audit's `rejected`
/// report, not the bound-field refusal.
#[test]
fn envelope_kind_fault_precedes_a_malformed_bound_field() {
    let mut verification = inside(Some(supported(RETAINED_U)), Some(Value::Null));
    change_package(&mut verification, |package| {
        mutate(package, "package_kind", |kind| {
            *kind = Value::Text("compiler-produced-bounded-pure/v1".to_owned());
        });
    });
    assert_relation_rejected(verification);
}

/// Re-encodes the package's embedded `program` with `change` applied.
fn change_program(request: &mut verifier::VerificationRequestV1, change: impl FnOnce(&mut Value)) {
    change_package(request, |package| {
        mutate(package, "program", |program| {
            let Value::Bytes(bytes) = program else {
                panic!("program bytes")
            };
            let mut body = decode(bytes).expect("program");
            change(&mut body);
            *program = Value::Bytes(encode(&body).expect("program"));
        });
    });
}

/// C015 rule 4 step 1 is the whole envelope, not only its discriminators:
/// an unknown outer key or an invalid embedded program `kind`, each with a
/// malformed top-level `semantic_bound`, gives the audit's `rejected` report.
#[test]
fn whole_envelope_precedes_a_malformed_bound_field() {
    let mut unknown = inside(Some(supported(RETAINED_U)), Some(Value::Null));
    change_package(&mut unknown, |package| {
        set_field(package, "unknown_field", Some(Value::Integer(0)));
    });
    assert_relation_rejected(unknown);

    let mut kind = inside(Some(supported(RETAINED_U)), Some(Value::Null));
    change_program(&mut kind, |program| {
        mutate(program, "kind", |value| {
            *value = Value::Text("compiler-produced-bounded-pure/v1".to_owned());
        });
    });
    assert_relation_rejected(kind);
}
