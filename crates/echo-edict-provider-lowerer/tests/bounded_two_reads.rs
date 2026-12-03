// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! Lower the actual compiler request for the proposed bounded read profile.

use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
    encode_canonical_cbor_v1 as encode, CanonicalValueV1 as Value,
};
use echo_edict_provider_lowerer::{
    lower, Artifact, BoundArtifact, Digest, DigestAlgorithm, LoweringOutputKind,
    LoweringOutputRequest, LoweringRequestV1, ProtocolVersionV1, ResourceRef, ResponseLimitsV1,
    SemanticInput, SemanticInputKind,
};

const PACKAGE: &str = "echo.operation-package/v1";

fn bound(coordinate: &str, domain: &str, bytes: Vec<u8>) -> BoundArtifact {
    let value = decode(&bytes).expect("compiler artifact is canonical");
    BoundArtifact {
        reference: ResourceRef {
            coordinate: coordinate.to_owned(),
            digest: Digest {
                algorithm: DigestAlgorithm::Sha256,
                bytes: digest(domain, &value).expect("artifact identity").to_vec(),
            },
        },
        artifact: Artifact {
            domain: domain.to_owned(),
            bytes,
        },
    }
}

fn fixture() -> LoweringRequestV1 {
    macro_rules! raw {
        ($name:literal) => {
            hex::decode(
                include_str!(concat!("fixtures/node-atom-two-reads/", $name, ".hex")).trim(),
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

fn field<'a>(value: &'a Value, name: &str) -> &'a Value {
    let Value::Map(entries) = value else {
        panic!("map required")
    };
    &entries
        .iter()
        .find(|(key, _)| key == &Value::Text(name.to_owned()))
        .expect("field required")
        .1
}

/// The two-read request lowers, and the package carries the compiler's
/// `U = 2 * (5 + 1,048,576) + 2 * (2 + 1)` (flyingrobots/amblicit#411): the
/// same value in the package and in its embedded program's target IR.
#[test]
fn the_two_read_request_lowers_with_the_compiler_bound() {
    let output = lower(fixture()).expect("two typed reads lower");
    assert_eq!(output.outputs.len(), 1);
    let package = decode(&output.outputs[0].artifact.bytes).expect("canonical package");
    let Value::Map(fields) = &package else {
        panic!("package map")
    };
    let bound = fields
        .iter()
        .find(|(key, _)| key == &Value::Text("semantic_bound".to_owned()))
        .expect("the package carries semantic_bound")
        .1
        .clone();
    assert_eq!(
        field(&bound, "tariff"),
        &Value::Text("ambyte-tariff/2".to_owned())
    );
    assert_eq!(field(&bound, "units"), &Value::Integer(2_097_168));
}

/// The package Echo's lowerer writes for the compiler's two-read request is
/// the retained two-read package, byte for byte: the runtime's tests read the
/// fixture, and this test is what ties it to the lowerer and the compiler.
#[test]
fn the_retained_two_read_package_is_the_lowerers_output() {
    let output = lower(fixture()).expect("two typed reads lower");
    let retained = hex::decode(
        include_str!(
            "../../warp-core/tests/fixtures/ambyte-two-reads/executable-operation-package.hex"
        )
        .trim(),
    )
    .expect("retained package hex");
    assert_eq!(output.outputs[0].artifact.bytes, retained);
}

#[test]
#[ignore = "prints the retained two-read package; redirect it to regenerate the fixture"]
fn write_the_retained_two_read_package() {
    let output = lower(fixture()).expect("two typed reads lower");
    let bytes = &output.outputs[0].artifact.bytes;
    let text: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    // Regenerate with `cargo test ... -- --ignored --nocapture <name> > warp-core/tests/fixtures/ambyte-two-reads/executable-operation-package.hex`
    // (the determinism guard bans file writes in tests).
    println!("{text}");
}
