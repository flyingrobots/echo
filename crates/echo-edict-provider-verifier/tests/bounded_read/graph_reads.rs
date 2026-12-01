// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Retained public compiler output for typed edge and guided closure reads.
//!
//! The packages and reports under `crates/warp-core/tests/fixtures/edict-graph-read`
//! were produced by the unmodified public compiler through the promoted
//! components. Each lowering request here is rebuilt only from the artifacts a
//! package itself embeds; nothing is authored or re-encoded.
use super::{
    assert_rejected, bound, change_package, changed_target_named, field, mutate, request, PACKAGE,
};
use echo_edict_canonical::{decode_canonical_cbor_v1 as decode, CanonicalValueV1 as Value};
use echo_edict_provider_lowerer::{
    lower, LoweringOutputKind, LoweringOutputRequest, LoweringRequestV1, ProtocolVersionV1,
    ResponseLimitsV1, SemanticInput, SemanticInputKind,
};
use echo_edict_provider_verifier as verifier;

const EDGE_PACKAGE: &str = include_str!(
    "../../../warp-core/tests/fixtures/edict-graph-read/edge-executable-operation-package.hex"
);
const EDGE_REPORT: &str =
    include_str!("../../../warp-core/tests/fixtures/edict-graph-read/edge-verification-report.hex");
const CLOSURE_PACKAGE: &str = include_str!(
    "../../../warp-core/tests/fixtures/edict-graph-read/closure-executable-operation-package.hex"
);
const CLOSURE_REPORT: &str = include_str!(
    "../../../warp-core/tests/fixtures/edict-graph-read/closure-verification-report.hex"
);
const TARGET_PROFILE: &[u8] = include_bytes!("../../resources/target-profile.echo-dpo.cbor");

fn text(value: &Value) -> &str {
    let Value::Text(text) = value else {
        panic!("text")
    };
    text
}

fn embedded(program: &Value, name: &str) -> Vec<u8> {
    let Value::Bytes(bytes) = field(program, name) else {
        panic!("embedded artifact")
    };
    bytes.clone()
}

/// The lowering request a public compiler sent, rebuilt from its package.
fn lowering_request(package_hex: &str) -> LoweringRequestV1 {
    let package = decode(&hex::decode(package_hex.trim()).expect("hex")).expect("package");
    let Value::Bytes(program) = field(&package, "program") else {
        panic!("program bytes")
    };
    let program = decode(program).expect("program");
    let core_bytes = embedded(&program, "core_artifact");
    let core = decode(&core_bytes).expect("core");
    let module = text(field(&core, "coordinate")).to_owned();
    let operation = text(field(&package, "operation_coordinate")).to_owned();
    let auxiliary =
        |role: &str, kind: &str, coordinate: &str, domain: &str, name: &str| SemanticInput {
            role: role.to_owned(),
            kind: SemanticInputKind::Auxiliary(kind.to_owned()),
            artifact: bound(coordinate, domain, embedded(&program, name)),
        };
    LoweringRequestV1 {
        protocol_version: ProtocolVersionV1 {
            major: 1,
            minor: 0,
            patch: 0,
        },
        core: bound(&module, "edict.core.module/v1", core_bytes),
        target_profile: bound(
            "echo.dpo@1",
            "edict.target-profile/v1",
            TARGET_PROFILE.to_vec(),
        ),
        semantic_inputs: vec![
            auxiliary(
                "01-lawpack-adapter",
                "lawpack-adapter",
                "consumer.graph.echo-adapter/v1",
                "edict.lawpack-adapter/v1",
                "lawpack_adapter_artifact",
            ),
            auxiliary(
                "02-lawpack-exports",
                "lawpack-exports",
                "consumer.graph.exports/v1",
                "edict.lawpack-exports/v1",
                "lawpack_exports_artifact",
            ),
            SemanticInput {
                role: "03-lawpack".to_owned(),
                kind: SemanticInputKind::Lawpack,
                artifact: bound(
                    "consumer.graph@1",
                    "edict.lawpack/v1",
                    embedded(&program, "lawpack_artifact"),
                ),
            },
            auxiliary(
                "04-source",
                "edict-source",
                &module,
                "edict.source/v1",
                "source_artifact",
            ),
            auxiliary(
                "05-target-configuration",
                "target-configuration",
                "echo.operation-lowering-configuration/v1",
                "echo.operation-lowering-configuration/v1",
                "target_configuration_artifact",
            ),
            auxiliary(
                "06-target-ir",
                "target-ir",
                "echo.span-ir/v2",
                "edict.target-ir.artifact/v1",
                "target_ir_artifact",
            ),
            auxiliary(
                "07-result-projection",
                "result-projection",
                &operation,
                "edict.result-projection.artifact/v1",
                "result_projection_artifact",
            ),
        ],
        requested_outputs: vec![LoweringOutputRequest {
            role: "executable-operation-package.echo".to_owned(),
            kind: LoweringOutputKind::GeneratedArtifact,
            domain: PACKAGE.to_owned(),
        }],
        limits: ResponseLimitsV1 {
            max_output_count: 1,
            max_total_response_bytes: 16 * 1024 * 1024,
            max_diagnostic_count: 8,
        },
    }
}

fn programs() -> [(&'static str, &'static str, &'static str); 2] {
    [
        ("edge", EDGE_PACKAGE, EDGE_REPORT),
        ("closure", CLOSURE_PACKAGE, CLOSURE_REPORT),
    ]
}

#[test]
fn the_native_lowerer_reproduces_each_public_graph_read_package_exactly() {
    for (name, package, _) in programs() {
        let output = lower(lowering_request(package)).expect("public request lowers natively");
        assert_eq!(
            hex::encode(&output.outputs[0].artifact.bytes),
            package.trim(),
            "{name}"
        );
    }
}

#[test]
fn the_separate_verifier_accepts_each_public_package_with_its_retained_report() {
    for (name, package, report) in programs() {
        let response = verifier::verify(request(lowering_request(package))).expect("verification");
        assert!(response.diagnostics.is_empty(), "{name}");
        assert_eq!(
            hex::encode(&response.outputs[0].artifact.bytes),
            report.trim(),
            "{name}"
        );
    }
}

/// A graph-read package may not claim the explicit node aperture: the
/// material it discovers is not nameable in advance.
#[test]
fn a_graph_package_relabelled_with_the_node_aperture_footprint_is_rejected() {
    for (_, package, _) in programs() {
        let mut substituted = request(lowering_request(package));
        change_package(&mut substituted, |package| {
            mutate(package, "footprint_contract_identity", |identity| {
                let mut hash = blake3::Hasher::new();
                hash.update(b"echo:operation-profile:v1\0");
                let profile = b"echo.operation.footprint.explicit-node-read-aperture/v1";
                hash.update(&(profile.len() as u64).to_le_bytes());
                hash.update(profile);
                *identity = Value::Bytes(hash.finalize().as_bytes().to_vec());
            });
        });
        assert_rejected(substituted);
    }
}

/// Coherently re-binding a graph step to another intrinsic does not make the
/// adapter's exported signature or failure mapping agree with it.
#[test]
fn a_graph_step_rebound_to_another_intrinsic_is_rejected() {
    for (intent, package, other) in [
        ("readEdges", EDGE_PACKAGE, "echo.dpo@1.closure-read"),
        (
            "readClosure",
            CLOSURE_PACKAGE,
            "echo.dpo@1.outgoing-edge-read",
        ),
        ("readClosure", CLOSURE_PACKAGE, "echo.dpo@1.node-atom-read"),
    ] {
        let mut rebound = request(lowering_request(package));
        changed_target_named(&mut rebound, intent, |intent| {
            mutate(intent, "steps", |steps| {
                let Value::Array(steps) = steps else {
                    panic!("steps")
                };
                mutate(&mut steps[0], "targetIntrinsic", |intrinsic| {
                    *intrinsic = Value::Text(other.to_owned());
                });
            });
        });
        assert_rejected(rebound);
    }
}

/// Swapping which authored arm handles the selector's insufficiency and
/// which handles malformed storage collapses two declared outcome classes.
#[test]
fn swapping_the_selector_and_storage_failure_arms_is_rejected() {
    let mut swapped = request(lowering_request(CLOSURE_PACKAGE));
    changed_target_named(&mut swapped, "readClosure", |intent| {
        mutate(intent, "steps", |steps| {
            let Value::Array(steps) = steps else {
                panic!("steps")
            };
            mutate(&mut steps[0], "obstructionArms", |arms| {
                let Value::Map(arms) = arms else {
                    panic!("arms")
                };
                let position = |tag: &str| {
                    arms.iter()
                        .position(|(key, _)| key == &Value::Text(tag.to_owned()))
                        .expect("declared arm")
                };
                let insufficient = position("echo.closure-selector-insufficient/v1");
                let malformed = position("echo.closure-storage-malformed/v1");
                let first = arms[insufficient].1.clone();
                arms[insufficient].1 = arms[malformed].1.clone();
                arms[malformed].1 = first;
            });
        });
    });
    assert_rejected(swapped);
}

fn assert_accepted(request: verifier::VerificationRequestV1) {
    let response = verifier::verify(request).expect("verification");
    let report = decode(&response.outputs[0].artifact.bytes).expect("report");
    assert_eq!(
        field(&report, "outcome"),
        &Value::Text("accepted".to_owned())
    );
}

/// Positive controls: each rejection above goes through the same re-encoding
/// and re-binding path as these no-op substitutions, which are accepted. The
/// rejections are therefore caused by the substituted content itself.
#[test]
fn the_same_substitutions_with_the_genuine_values_are_accepted() {
    for (_, package, _) in programs() {
        let mut genuine = request(lowering_request(package));
        change_package(&mut genuine, |package| {
            mutate(package, "footprint_contract_identity", |identity| {
                let mut hash = blake3::Hasher::new();
                hash.update(b"echo:operation-profile:v1\0");
                let profile = b"echo.operation.footprint.typed-graph-read-aperture/v1";
                hash.update(&(profile.len() as u64).to_le_bytes());
                hash.update(profile);
                *identity = Value::Bytes(hash.finalize().as_bytes().to_vec());
            });
        });
        assert_accepted(genuine);
    }
    for (intent, package, own) in [
        ("readEdges", EDGE_PACKAGE, "echo.dpo@1.outgoing-edge-read"),
        ("readClosure", CLOSURE_PACKAGE, "echo.dpo@1.closure-read"),
    ] {
        let mut same = request(lowering_request(package));
        changed_target_named(&mut same, intent, |intent| {
            mutate(intent, "steps", |steps| {
                let Value::Array(steps) = steps else {
                    panic!("steps")
                };
                mutate(&mut steps[0], "targetIntrinsic", |intrinsic| {
                    *intrinsic = Value::Text(own.to_owned());
                });
            });
        });
        assert_accepted(same);
    }
}

/// A1, Table 56c: a graph-read intent or package carrying a bound, even a
/// malformed one, is refused as `semantic-bound-unexpected` by the lowerer
/// (intent field) and by the verifier (each field on its own, the other
/// absent). The packages without either field are the controls above.
#[test]
fn a_graph_read_bound_is_refused_by_each_boundary() {
    use echo_edict_provider_lowerer::ProviderRefusalKind as LK;
    let bound = || {
        Value::Map(vec![
            (
                Value::Text("tariff".to_owned()),
                Value::Text("ambyte-tariff/2".to_owned()),
            ),
            (Value::Text("units".to_owned()), Value::Integer(8)),
        ])
    };
    for (intent, package) in [
        ("readEdges", EDGE_PACKAGE),
        ("readClosure", CLOSURE_PACKAGE),
    ] {
        for value in [bound(), Value::Null] {
            // Lowerer: the intent field.
            let mut lowering = lowering_request(package);
            let target = &mut lowering.semantic_inputs[5].artifact;
            let mut ir = decode(&target.artifact.bytes).expect("target");
            mutate(&mut ir, "intents", |intents| {
                mutate(intents, intent, |entry| {
                    let Value::Map(entries) = entry else {
                        panic!("intent")
                    };
                    entries.push((Value::Text("semanticBound".to_owned()), value.clone()));
                });
            });
            *target = bound_artifact(&ir);
            let refusal = lower(lowering).expect_err("lowerer refuses the field");
            assert_eq!(refusal.kind, LK::InvalidSemanticArtifact);
            assert_eq!(refusal.subject.as_deref(), Some("semanticBound"));
            assert!(refusal
                .diagnostics
                .iter()
                .any(|d| d.code == "echo.provider.semantic-bound-unexpected"));

            // Verifier: the top-level field alone.
            let mut top = request(lowering_request(package));
            change_package(&mut top, |package| {
                let Value::Map(entries) = package else {
                    panic!("package")
                };
                entries.push((Value::Text("semantic_bound".to_owned()), value.clone()));
            });
            let refusal = verifier::verify(top).expect_err("verifier refuses semantic_bound");
            assert_eq!(refusal.subject.as_deref(), Some("semantic_bound"));
            assert!(refusal
                .diagnostics
                .iter()
                .any(|d| d.code == "echo.provider.semantic-bound-unexpected"));

            // Verifier: the embedded field alone.
            let mut embedded = request(lowering_request(package));
            changed_target_named(&mut embedded, intent, |entry| {
                let Value::Map(entries) = entry else {
                    panic!("intent")
                };
                entries.push((Value::Text("semanticBound".to_owned()), value.clone()));
            });
            let refusal = verifier::verify(embedded).expect_err("verifier refuses semanticBound");
            assert_eq!(refusal.subject.as_deref(), Some("semanticBound"));
            assert!(refusal
                .diagnostics
                .iter()
                .any(|d| d.code == "echo.provider.semantic-bound-unexpected"));
        }
    }
}

fn bound_artifact(target: &Value) -> echo_edict_provider_lowerer::BoundArtifact {
    bound(
        "echo.span-ir/v2",
        "edict.target-ir.artifact/v1",
        echo_edict_canonical::encode_canonical_cbor_v1(target).expect("target bytes"),
    )
}
