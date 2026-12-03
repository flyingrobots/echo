// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "an on-demand measurement harness reports to the terminal and fails loudly"
)]
//! echo#1124 measurement harness: lower a provider lowering request that the
//! public compiler wrote (`AMBLICIT_DUMP_REQUEST`) with this lowerer, natively,
//! and write the executable operation package. Run on demand only:
//! `REPLACE_RANGE_REQUEST=<dir> REPLACE_RANGE_PACKAGE=<file> cargo test -p
//! echo-edict-provider-lowerer --test replace_range_measure -- --ignored`.

use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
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

#[test]
#[ignore = "measurement harness for echo#1124; needs REPLACE_RANGE_REQUEST"]
fn replace_range_request_is_lowered() {
    let dir = std::path::PathBuf::from(
        std::env::var("REPLACE_RANGE_REQUEST").expect("REPLACE_RANGE_REQUEST"),
    );
    let index = std::fs::read_to_string(dir.join("index.tsv")).expect("index");
    let mut core = None;
    let mut profile = None;
    let mut inputs = Vec::new();
    for line in index.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let bytes = std::fs::read(dir.join(format!("{}.cbor", f[0]))).expect("bytes");
        let artifact = bound(f[2], f[3], bytes);
        match f[0] {
            "core" => core = Some(artifact),
            "profile" => profile = Some(artifact),
            role => {
                let kind = if role == "03-lawpack" {
                    SemanticInputKind::Lawpack
                } else {
                    let suffix = role.split_once('-').unwrap().1;
                    SemanticInputKind::Auxiliary(match suffix {
                        "source" => "edict-source-closure".to_owned(),
                        other => other.to_owned(),
                    })
                };
                inputs.push(SemanticInput {
                    role: role.to_owned(),
                    kind,
                    artifact,
                });
            }
        }
    }
    let request = LoweringRequestV1 {
        protocol_version: ProtocolVersionV1 {
            major: 1,
            minor: 0,
            patch: 0,
        },
        core: core.unwrap(),
        target_profile: profile.unwrap(),
        semantic_inputs: inputs,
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
    };
    let outcome = lower(request).unwrap_or_else(|refusal| panic!("lowerer refused: {refusal:?}"));
    let package = &outcome.outputs[0].artifact.bytes;
    let out = std::env::var("REPLACE_RANGE_PACKAGE").expect("REPLACE_RANGE_PACKAGE");
    std::fs::write(&out, package).expect("write package");
    println!("REPLACE_RANGE_PACKAGE_BYTES {}", package.len());
}
