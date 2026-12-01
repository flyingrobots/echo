// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Runs Echo's verifier component logic (`echo_edict_provider_verifier::verify`)
//! over the retained package with the captured compiler inputs it was lowered
//! from, so that W9 asserts the VERIFIER's own judgment of `U` rather than
//! reading a package field. Inputs are the verifier crate's captured
//! fixtures, included by path.

use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest,
    CanonicalValueV1 as Value,
};
use echo_edict_provider_lowerer as lowerer;
use echo_edict_provider_verifier as verifier;

const PACKAGE: &str = "echo.operation-package/v1";

/// The target profile is the one input the package does not embed; it is
/// pinned by the package's `target_profile_identity`, which is checked.
const PROFILE_HEX: &str = include_str!(
    "../../../../crates/echo-edict-provider-verifier/tests/fixtures/node-atom-read/profile.hex"
);

fn decode_hex(text: &str) -> Vec<u8> {
    let text = text.trim();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap_or_default())
        .collect()
}

fn bound(coordinate: &str, domain: &str, bytes: Vec<u8>) -> verifier::BoundArtifact {
    let value: Value = decode(&bytes).unwrap_or_else(|e| panic!("{e:?}"));
    verifier::BoundArtifact {
        reference: verifier::ResourceRef {
            coordinate: coordinate.to_owned(),
            digest: verifier::Digest {
                algorithm: verifier::DigestAlgorithm::Sha256,
                bytes: digest(domain, &value)
                    .unwrap_or_else(|e| panic!("{e:?}"))
                    .to_vec(),
            },
        },
        artifact: verifier::Artifact {
            domain: domain.to_owned(),
            bytes,
        },
    }
}

fn entry(value: &Value, key: &str) -> Value {
    let Value::Map(entries) = value else {
        panic!("a map")
    };
    entries
        .iter()
        .find(|(name, _)| *name == Value::Text(key.to_owned()))
        .unwrap_or_else(|| panic!("no field {key}"))
        .1
        .clone()
}

fn embedded(program: &Value, key: &str) -> Vec<u8> {
    let Value::Bytes(bytes) = entry(program, key) else {
        panic!("{key} is bytes")
    };
    bytes
}

/// What the verifier's public entry point did, kept apart by kind.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// A report whose `outcome` is `accepted`, with the bound the verifier
    /// recomputed and reports in its public result (tariff and units), when
    /// it reports one.
    Accepted {
        /// The verifier's recomputed `U`.
        recomputed: Option<(String, u64)>,
    },
    /// A report with another `outcome` text.
    Rejected(String),
    /// The component refused to adjudicate: its subject and diagnostic codes.
    Refused {
        /// The refusal's subject.
        subject: Option<String>,
        /// The diagnostic codes, in order.
        codes: Vec<String>,
    },
    /// A response without a decodable report `outcome`.
    NoOutcome,
}

/// Runs the verifier over `package` and the closure artifacts it embeds, plus
/// the target profile its `target_profile_identity` pins. The verifier
/// recomputes `U` itself and compares it with both carried fields; it reports
/// accepted or rejected (or refuses). On acceptance its public result names
/// the recomputed bound in an Info diagnostic, read here by its stable code.
pub fn verify_package(package: Vec<u8>) -> Verdict {
    let root: Value = decode(&package).unwrap_or_else(|e| panic!("{e:?}"));
    let program: Value = decode(&embedded(&root, "program")).unwrap_or_else(|e| panic!("{e:?}"));
    let profile = decode_hex(PROFILE_HEX);
    let profile_value: Value = decode(&profile).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        Value::Bytes(
            digest("edict.target-profile/v1", &profile_value)
                .unwrap_or_else(|e| panic!("{e:?}"))
                .to_vec()
        ),
        entry(&root, "target_profile_identity"),
        "the profile is the one the package pins"
    );
    let aux = |kind: &str| verifier::SemanticInputKind::Auxiliary(kind.to_owned());
    let input = |role: &str, kind, artifact| verifier::SemanticInput {
        role: role.to_owned(),
        kind,
        artifact,
    };
    let semantic_inputs = vec![
        input(
            "01-lawpack-adapter",
            aux("lawpack-adapter"),
            bound(
                "jedit.text.echo-adapter/v1",
                "edict.lawpack-adapter/v1",
                embedded(&program, "lawpack_adapter_artifact"),
            ),
        ),
        input(
            "02-lawpack-exports",
            aux("lawpack-exports"),
            bound(
                "jedit.text.exports/v1",
                "edict.lawpack-exports/v1",
                embedded(&program, "lawpack_exports_artifact"),
            ),
        ),
        input(
            "03-lawpack",
            verifier::SemanticInputKind::Lawpack,
            bound(
                "jedit.text@1",
                "edict.lawpack/v1",
                embedded(&program, "lawpack_artifact"),
            ),
        ),
        input(
            "04-source",
            aux("edict-source"),
            bound(
                "jedit.text.replace_range@1",
                "edict.source/v1",
                embedded(&program, "source_artifact"),
            ),
        ),
        input(
            "05-target-configuration",
            aux("target-configuration"),
            bound(
                "echo.operation-lowering-configuration/v1",
                "echo.operation-lowering-configuration/v1",
                embedded(&program, "target_configuration_artifact"),
            ),
        ),
        input(
            "07-result-projection",
            aux("result-projection"),
            bound(
                "jedit.text.replace_range@1.replaceRange",
                "edict.result-projection.artifact/v1",
                embedded(&program, "result_projection_artifact"),
            ),
        ),
        input(
            "executable-operation-package.echo",
            aux("executable-operation-package"),
            bound("executable-operation-package.echo", PACKAGE, package),
        ),
    ];
    let request = verifier::VerificationRequestV1 {
        protocol_version: verifier::ProtocolVersionV1 {
            major: 1,
            minor: 0,
            patch: 0,
        },
        core: bound(
            "jedit.text.replace_range@1",
            "edict.core.module/v1",
            embedded(&program, "core_artifact"),
        ),
        target_profile: bound("echo.dpo@1", "edict.target-profile/v1", profile),
        target_ir: bound(
            "echo.span-ir/v2",
            "edict.target-ir.artifact/v1",
            embedded(&program, "target_ir_artifact"),
        ),
        semantic_inputs,
        requested_outputs: vec![verifier::VerificationOutputRequest {
            role: "verifier-report.echo-operation".to_owned(),
            kind: verifier::VerificationOutputKind::VerifierReport,
            domain: "echo.operation-package-verifier-report/v1".to_owned(),
        }],
        limits: verifier::ResponseLimitsV1 {
            max_output_count: 1,
            max_diagnostic_count: 8,
            max_total_response_bytes: 16 * 1024 * 1024,
        },
    };
    match verifier::verify(request) {
        Ok(response) => {
            let recomputed = recomputed_bound(&response.diagnostics);
            response
                .outputs
                .iter()
                .find_map(
                    |o| match entry_opt(&decode(&o.artifact.bytes).ok()?, "outcome")? {
                        Value::Text(text) => Some(text),
                        _ => None,
                    },
                )
                .map_or(Verdict::NoOutcome, |text| {
                    if text == "accepted" {
                        Verdict::Accepted { recomputed }
                    } else {
                        Verdict::Rejected(text)
                    }
                })
        }
        Err(refusal) => Verdict::Refused {
            subject: refusal.subject,
            codes: refusal.diagnostics.into_iter().map(|d| d.code).collect(),
        },
    }
}

/// The verifier's recomputed bound from its result's diagnostics: the one
/// Info diagnostic coded `echo.verifier.bounded-read-bound`, whose message is
/// `tariff=<tariff> units=<units>`.
fn recomputed_bound(diagnostics: &[verifier::Diagnostic]) -> Option<(String, u64)> {
    let mut found = diagnostics
        .iter()
        .filter(|d| d.code == "echo.verifier.bounded-read-bound");
    let diagnostic = found.next()?;
    assert!(found.next().is_none(), "one recomputed bound");
    assert_eq!(diagnostic.severity, verifier::DiagnosticSeverity::Info);
    let (tariff, units) = diagnostic
        .message
        .strip_prefix("tariff=")?
        .split_once(" units=")?;
    Some((tariff.to_owned(), units.parse().ok()?))
}

fn entry_opt(value: &Value, key: &str) -> Option<Value> {
    let Value::Map(entries) = value else {
        return None;
    };
    entries
        .iter()
        .find(|(name, _)| *name == Value::Text(key.to_owned()))
        .map(|(_, v)| v.clone())
}

fn lbound(coordinate: &str, domain: &str, bytes: Vec<u8>) -> lowerer::BoundArtifact {
    let value: Value = decode(&bytes).unwrap_or_else(|e| panic!("{e:?}"));
    lowerer::BoundArtifact {
        reference: lowerer::ResourceRef {
            coordinate: coordinate.to_owned(),
            digest: lowerer::Digest {
                algorithm: lowerer::DigestAlgorithm::Sha256,
                bytes: digest(domain, &value)
                    .unwrap_or_else(|e| panic!("{e:?}"))
                    .to_vec(),
            },
        },
        artifact: lowerer::Artifact {
            domain: domain.to_owned(),
            bytes,
        },
    }
}

/// Runs the lowerer's public lowering function (`echo_edict_provider_lowerer::lower`,
/// the function the component exports) over the compiler-produced inputs the
/// retained package embeds, the target IR (carrying the compiler's
/// `semanticBound`) among them, and returns the package it emits.
pub fn lower_package(package: &[u8]) -> Vec<u8> {
    let root: Value = decode(package).unwrap_or_else(|e| panic!("{e:?}"));
    let program: Value = decode(&embedded(&root, "program")).unwrap_or_else(|e| panic!("{e:?}"));
    let aux = |k: &str| lowerer::SemanticInputKind::Auxiliary(k.to_owned());
    let input = |role: &str, kind, artifact| lowerer::SemanticInput {
        role: role.to_owned(),
        kind,
        artifact,
    };
    let inputs = vec![
        input(
            "01-lawpack-adapter",
            aux("lawpack-adapter"),
            lbound(
                "jedit.text.echo-adapter/v1",
                "edict.lawpack-adapter/v1",
                embedded(&program, "lawpack_adapter_artifact"),
            ),
        ),
        input(
            "02-lawpack-exports",
            aux("lawpack-exports"),
            lbound(
                "jedit.text.exports/v1",
                "edict.lawpack-exports/v1",
                embedded(&program, "lawpack_exports_artifact"),
            ),
        ),
        input(
            "03-lawpack",
            lowerer::SemanticInputKind::Lawpack,
            lbound(
                "jedit.text@1",
                "edict.lawpack/v1",
                embedded(&program, "lawpack_artifact"),
            ),
        ),
        input(
            "04-source",
            aux("edict-source"),
            lbound(
                "jedit.text.replace_range@1",
                "edict.source/v1",
                embedded(&program, "source_artifact"),
            ),
        ),
        input(
            "05-target-configuration",
            aux("target-configuration"),
            lbound(
                "echo.operation-lowering-configuration/v1",
                "echo.operation-lowering-configuration/v1",
                embedded(&program, "target_configuration_artifact"),
            ),
        ),
        input(
            "06-target-ir",
            aux("target-ir"),
            lbound(
                "echo.span-ir/v2",
                "edict.target-ir.artifact/v1",
                embedded(&program, "target_ir_artifact"),
            ),
        ),
        input(
            "07-result-projection",
            aux("result-projection"),
            lbound(
                "jedit.text.replace_range@1.replaceRange",
                "edict.result-projection.artifact/v1",
                embedded(&program, "result_projection_artifact"),
            ),
        ),
    ];
    let request = lowerer::LoweringRequestV1 {
        protocol_version: lowerer::ProtocolVersionV1 {
            major: 1,
            minor: 0,
            patch: 0,
        },
        core: lbound(
            "jedit.text.replace_range@1",
            "edict.core.module/v1",
            embedded(&program, "core_artifact"),
        ),
        target_profile: lbound(
            "echo.dpo@1",
            "edict.target-profile/v1",
            decode_hex(PROFILE_HEX),
        ),
        semantic_inputs: inputs,
        requested_outputs: vec![lowerer::LoweringOutputRequest {
            role: "executable-operation-package.echo".to_owned(),
            kind: lowerer::LoweringOutputKind::GeneratedArtifact,
            domain: PACKAGE.to_owned(),
        }],
        limits: lowerer::ResponseLimitsV1 {
            max_output_count: 1,
            max_total_response_bytes: 16 * 1024 * 1024,
            max_diagnostic_count: 8,
        },
    };
    lowerer::lower(request)
        .unwrap_or_else(|e| panic!("the lowerer refused: {e:?}"))
        .outputs
        .remove(0)
        .artifact
        .bytes
}
