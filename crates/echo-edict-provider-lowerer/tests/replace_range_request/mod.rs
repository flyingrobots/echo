// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lowering requests for the revised ReplaceRange (flyingrobots/echo#1231)
//! and the effect-bound one (flyingrobots/echo#1277), shared by the tests that
//! lower them.

use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
};
use echo_edict_provider_lowerer::{
    Artifact, BoundArtifact, Digest, DigestAlgorithm, LoweringOutputKind, LoweringOutputRequest,
    LoweringRequestV1, ProtocolVersionV1, ResourceRef, ResponseLimitsV1, SemanticInput,
    SemanticInputKind,
};

macro_rules! fixture {
    ($dir:literal, $name:literal) => {
        include_bytes!(concat!("../fixtures/", $dir, "/", $name, ".cbor")).to_vec()
    };
}

/// Bind canonical bytes under their recomputed identity.
fn bound(coordinate: &str, domain: &str, bytes: Vec<u8>) -> BoundArtifact {
    let value = decode(&bytes).expect("fixture artifact is canonical");
    let identity = digest(domain, &value).expect("artifact identity").to_vec();
    BoundArtifact {
        reference: ResourceRef {
            coordinate: coordinate.to_owned(),
            digest: Digest {
                algorithm: DigestAlgorithm::Sha256,
                bytes: identity,
            },
        },
        artifact: Artifact {
            domain: domain.to_owned(),
            bytes,
        },
    }
}

fn input(role: &str, kind: SemanticInputKind, artifact: BoundArtifact) -> SemanticInput {
    SemanticInput {
        role: role.to_owned(),
        kind,
        artifact,
    }
}

fn auxiliary(name: &str) -> SemanticInputKind {
    SemanticInputKind::Auxiliary(name.to_owned())
}

macro_rules! replace_range_request {
    ($dir:literal) => {
        lowering_request!(
            $dir,
            "jedit.text.replace_range@2",
            "jedit.text.echo-adapter/v2",
            "jedit.text.exports/v2",
            "jedit.text@2",
            "jedit.text.replace_range@2.replaceRange",
            ("edict-source-closure", "edict.source-closure/v1")
        )
    };
}

/// A dumped lowering request (`index.tsv` names each coordinate): the
/// program, adapter, exports, lawpack and result-projection coordinates, and
/// the source input's kind and domain (a module closure, or one source file).
macro_rules! lowering_request {
    ($dir:literal, $program:literal, $adapter:literal, $exports:literal, $lawpack:literal, $projection:literal, ($source_kind:literal, $source_domain:literal)) => {{
        LoweringRequestV1 {
            protocol_version: ProtocolVersionV1 {
                major: 1,
                minor: 0,
                patch: 0,
            },
            core: bound(
                $program,
                "edict.core.module/v1",
                fixture!($dir, "core"),
            ),
            target_profile: bound(
                "echo.dpo@2",
                "edict.target-profile/v1",
                fixture!($dir, "profile"),
            ),
            semantic_inputs: vec![
                input(
                    "01-lawpack-adapter",
                    auxiliary("lawpack-adapter"),
                    bound(
                        $adapter,
                        "edict.lawpack-adapter/v1",
                        fixture!($dir, "01-lawpack-adapter"),
                    ),
                ),
                input(
                    "02-lawpack-exports",
                    auxiliary("lawpack-exports"),
                    bound(
                        $exports,
                        "edict.lawpack-exports/v1",
                        fixture!($dir, "02-lawpack-exports"),
                    ),
                ),
                input(
                    "03-lawpack",
                    SemanticInputKind::Lawpack,
                    bound(
                        $lawpack,
                        "edict.lawpack/v1",
                        fixture!($dir, "03-lawpack"),
                    ),
                ),
                input(
                    "04-source",
                    auxiliary($source_kind),
                    bound(
                        $program,
                        $source_domain,
                        fixture!($dir, "04-source"),
                    ),
                ),
                input(
                    "05-target-configuration",
                    auxiliary("target-configuration"),
                    bound(
                        "echo.operation-lowering-configuration/v1",
                        "echo.operation-lowering-configuration/v1",
                        fixture!($dir, "05-target-configuration"),
                    ),
                ),
                input(
                    "06-target-ir",
                    auxiliary("target-ir"),
                    bound(
                        "echo.span-ir/v3",
                        "edict.target-ir.artifact/v1",
                        fixture!($dir, "06-target-ir"),
                    ),
                ),
                input(
                    "07-result-projection",
                    auxiliary("result-projection"),
                    bound(
                        $projection,
                        "edict.result-projection.artifact/v1",
                        fixture!($dir, "07-result-projection"),
                    ),
                ),
            ],
            requested_outputs: vec![LoweringOutputRequest {
                role: "executable-operation-package.echo".to_owned(),
                kind: LoweringOutputKind::GeneratedArtifact,
                domain: "echo.operation-package/v1".to_owned(),
            }],
            limits: ResponseLimitsV1 {
                max_output_count: 1,
                max_total_response_bytes: 1024 * 1024,
                max_diagnostic_count: 8,
            },
        }
    }};
}

/// The request the public compiler sent for jedit `67a85dc4` (echo#1231).
#[allow(dead_code)]
pub fn revised_replace_range() -> LoweringRequestV1 {
    replace_range_request!("replace-range-revised")
}

/// The request the public compiler sent at Amblicit `11dcb097` for jedit
/// `cb32456`, whose Target IR intent carries `effectBound` and `effectKeys`
/// (echo#1277).
#[allow(dead_code)]
pub fn effect_bound_replace_range() -> LoweringRequestV1 {
    replace_range_request!("replace-range-effect-bound")
}

/// The request the public compiler sent at Amblicit `a4e17b69`
/// (flyingrobots/amblicit#453) for `link` whose read arms build obstruction
/// payloads (flyingrobots/echo#1312).
#[allow(dead_code)]
pub fn link_arm_payload() -> LoweringRequestV1 {
    lowering_request!(
        "link-arm-payload",
        "consumer.links.program@1",
        "consumer.links.echo-adapter/v1",
        "consumer.links.exports/v1",
        "consumer.links@1",
        "consumer.links.program@1.link",
        ("edict-source", "edict.source/v1")
    )
}
