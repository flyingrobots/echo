// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The verifier over the compiler's two-read program (flyingrobots/amblicit#411,
//! `U = 2 * (5 + 1,048,576) + 2 * (2 + 1)` = 2,097,168): the package the
//! lowerer writes is accepted at `U` and refused at `U - 1`, and the bound the
//! verifier recomputed is the compiler's.

use super::semantic_bound::{set_field, supported};
use super::{bound, change_package, changed_target_named, field, request};
use echo_edict_canonical::{decode_canonical_cbor_v1 as decode, CanonicalValueV1 as Value};
use echo_edict_provider_lowerer::{
    Artifact, BoundArtifact, LoweringOutputKind, LoweringOutputRequest, LoweringRequestV1,
    ProtocolVersionV1, ResponseLimitsV1, SemanticInput, SemanticInputKind,
};
use echo_edict_provider_verifier as verifier;

const PACKAGE: &str = "echo.operation-package/v1";
/// `2 * (5 + 1,048,576) + 2 * (2 + 1)`, summed from the tariff by hand.
const TWO_READ_U: i128 = 2 * (5 + 1_048_576) + 2 * (2 + 1);

pub fn two_reads() -> LoweringRequestV1 {
    macro_rules! raw {
        ($name:literal) => {
            hex::decode(
                include_str!(concat!("../fixtures/node-atom-two-reads/", $name, ".hex")).trim(),
            )
            .expect("captured compiler bytes")
        };
    }
    let inputs = [
        (
            "01-lawpack-adapter",
            SemanticInputKind::Auxiliary("lawpack-adapter".to_owned()),
            "jedit.text.echo-adapter/v1",
            "edict.lawpack-adapter/v1",
            raw!("01-lawpack-adapter"),
        ),
        (
            "02-lawpack-exports",
            SemanticInputKind::Auxiliary("lawpack-exports".to_owned()),
            "jedit.text.exports/v1",
            "edict.lawpack-exports/v1",
            raw!("02-lawpack-exports"),
        ),
        (
            "03-lawpack",
            SemanticInputKind::Lawpack,
            "jedit.text@1",
            "edict.lawpack/v1",
            raw!("03-lawpack"),
        ),
        (
            "04-source",
            SemanticInputKind::Auxiliary("edict-source".to_owned()),
            "jedit.text.replace_two_ranges@1",
            "edict.source/v1",
            raw!("04-source"),
        ),
        (
            "05-target-configuration",
            SemanticInputKind::Auxiliary("target-configuration".to_owned()),
            "echo.operation-lowering-configuration/v1",
            "echo.operation-lowering-configuration/v1",
            raw!("05-target-configuration"),
        ),
        (
            "06-target-ir",
            SemanticInputKind::Auxiliary("target-ir".to_owned()),
            "echo.span-ir/v2",
            "edict.target-ir.artifact/v1",
            raw!("06-target-ir"),
        ),
        (
            "07-result-projection",
            SemanticInputKind::Auxiliary("result-projection".to_owned()),
            "jedit.text.replace_two_ranges@1.replaceRange",
            "edict.result-projection.artifact/v1",
            raw!("07-result-projection"),
        ),
    ];
    LoweringRequestV1 {
        protocol_version: ProtocolVersionV1 {
            major: 1,
            minor: 0,
            patch: 0,
        },
        core: bound(
            "jedit.text.replace_two_ranges@1",
            "edict.core.module/v1",
            raw!("core"),
        ),
        target_profile: bound("echo.dpo@1", "edict.target-profile/v1", raw!("profile")),
        semantic_inputs: inputs
            .into_iter()
            .map(|(role, kind, coordinate, domain, bytes)| SemanticInput {
                role: role.to_owned(),
                kind,
                artifact: bound(coordinate, domain, bytes),
            })
            .collect(),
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

#[test]
fn two_read_u_is_the_compilers() {
    assert_eq!(TWO_READ_U, 2_097_168);
}

#[test]
fn the_verifier_accepts_the_two_read_package_at_u_and_reports_it() {
    let request = request(two_reads());
    let package = decode(&request.semantic_inputs[6].artifact.artifact.bytes).expect("package");
    assert_eq!(field(&package, "semantic_bound"), &supported(TWO_READ_U));
    let (result, bound) = verifier::verify_reporting_bound(request);
    let response = result.expect("the two-read package verifies");
    let report = decode(&response.outputs[0].artifact.bytes).expect("report");
    assert_eq!(
        field(&report, "outcome"),
        &Value::Text("accepted".to_owned())
    );
    assert_eq!(
        bound,
        Some(verifier::RecomputedBoundV1 {
            tariff: "ambyte-tariff/2",
            units: 2_097_168,
        })
    );
}

#[test]
fn the_verifier_refuses_the_two_read_package_at_u_minus_one() {
    let mut request = request(two_reads());
    let low = supported(TWO_READ_U - 1);
    changed_target_named(&mut request, "replaceRange", |intent| {
        set_field(intent, "semanticBound", Some(low.clone()));
    });
    change_package(&mut request, |package| {
        set_field(package, "semantic_bound", Some(low.clone()));
    });
    let (result, bound) = verifier::verify_reporting_bound(request);
    assert!(result.is_err(), "U - 1 is not the bound: {result:?}");
    assert_eq!(bound, None);
}

/// The retained verifier report of the pair program (two reads of distinct
/// atoms, inside the domain) is the verifier's output for the compiler's
/// pair request, so the runtime's fixture cannot drift from either.
#[test]
fn the_retained_pair_report_is_the_verifiers_output() {
    let response = verifier::verify(request(super::pair())).expect("the pair verifies");
    let retained = hex::decode(
        include_str!(
            "../../../warp-core/tests/fixtures/edict-node-read/pair-verification-report.hex"
        )
        .trim(),
    )
    .expect("retained report hex");
    assert_eq!(response.outputs[0].artifact.bytes, retained);
}

#[test]
#[ignore = "prints the retained pair report; redirect it to regenerate the fixture"]
fn write_the_retained_pair_report() {
    let response = verifier::verify(request(super::pair())).expect("the pair verifies");
    let text: String = response.outputs[0]
        .artifact
        .bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    // Regenerate with `cargo test ... -- --ignored --nocapture <name> > warp-core/tests/fixtures/edict-node-read/pair-verification-report.hex`
    // (the determinism guard bans file writes in tests).
    println!("{text}");
}
