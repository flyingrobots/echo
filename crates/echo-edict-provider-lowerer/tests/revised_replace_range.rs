// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
#![allow(clippy::expect_used, clippy::panic)]
//! The revised ReplaceRange lowers under the raised helper work budget
//! (flyingrobots/echo#1231), and the effect-bound one carries its effect
//! profile into the package (flyingrobots/echo#1277).
//!
//! `fixtures/replace-range-revised` is the lowering request the public
//! compiler sent for jedit `67a85dc4` at Amblicit `b9e79c9c` with
//! flyingrobots/amblicit#416, retained by the native replay of
//! flyingrobots/echo#1124. Under the old budget of 65,536 the lowerer refused it
//! at `effect-program.helpers.function`; the whole package needs 645,516.

use echo_edict_canonical::{
    decode_canonical_cbor_v1 as decode, digest_canonical_value_bytes_v1 as digest, CanonicalValueV1,
};
use echo_edict_provider_lowerer::{
    lower, Artifact, BoundArtifact, Digest, DigestAlgorithm, LoweringOutputKind,
    LoweringOutputRequest, LoweringRequestV1, ProtocolVersionV1, ResourceRef, ResponseLimitsV1,
    SemanticInput, SemanticInputKind,
};

macro_rules! fixture {
    ($dir:literal, $name:literal) => {
        include_bytes!(concat!("fixtures/", $dir, "/", $name, ".cbor")).to_vec()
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
    ($dir:literal) => {{
        LoweringRequestV1 {
            protocol_version: ProtocolVersionV1 {
                major: 1,
                minor: 0,
                patch: 0,
            },
            core: bound(
                "jedit.text.replace_range@2",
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
                        "jedit.text.echo-adapter/v2",
                        "edict.lawpack-adapter/v1",
                        fixture!($dir, "01-lawpack-adapter"),
                    ),
                ),
                input(
                    "02-lawpack-exports",
                    auxiliary("lawpack-exports"),
                    bound(
                        "jedit.text.exports/v2",
                        "edict.lawpack-exports/v1",
                        fixture!($dir, "02-lawpack-exports"),
                    ),
                ),
                input(
                    "03-lawpack",
                    SemanticInputKind::Lawpack,
                    bound(
                        "jedit.text@2",
                        "edict.lawpack/v1",
                        fixture!($dir, "03-lawpack"),
                    ),
                ),
                input(
                    "04-source",
                    auxiliary("edict-source-closure"),
                    bound(
                        "jedit.text.replace_range@2",
                        "edict.source-closure/v1",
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
                        "jedit.text.replace_range@2.replaceRange",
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

fn revised_replace_range() -> LoweringRequestV1 {
    replace_range_request!("replace-range-revised")
}

#[test]
fn the_revised_replace_range_lowers() {
    match lower(revised_replace_range()) {
        Ok(success) => assert_eq!(success.outputs.len(), 1),
        Err(refusal) => {
            let codes: Vec<&str> = refusal
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.code.as_str())
                .collect();
            panic!("the revised ReplaceRange is refused: {codes:?}");
        }
    }
}

/// The value of `key` in canonical map `value`.
fn entry<'a>(value: &'a CanonicalValueV1, key: &str) -> &'a CanonicalValueV1 {
    let CanonicalValueV1::Map(entries) = value else {
        panic!("`{key}`: not a map");
    };
    entries
        .iter()
        .find_map(|(k, v)| matches!(k, CanonicalValueV1::Text(k) if k == key).then_some(v))
        .unwrap_or_else(|| panic!("no `{key}`"))
}

/// flyingrobots/echo#1277: the ReplaceRange request the public compiler sent
/// at Amblicit `11dcb097` for jedit `cb32456` with the six key templates of
/// the flyingrobots/amblicit#439 ruling. Its Target IR intent carries
/// `effectBound` (`U` = 50,516,401,070 `ambyte-tariff/3` units) and
/// `effectKeys`; the package carries them as `effect_profile` and
/// `key_declaration` (ruling C022 rules 3 and 6).
#[test]
fn the_effect_bound_replace_range_package_carries_its_effect_profile() {
    let request = replace_range_request!("replace-range-effect-bound");
    let target = decode(&request.semantic_inputs[5].artifact.artifact.bytes).expect("target IR");
    let lowered = entry(entry(&target, "intents"), "replaceRange");
    let CanonicalValueV1::Bytes(effect_keys) = entry(lowered, "effectKeys").clone() else {
        panic!("effectKeys is bytes");
    };
    let success = lower(request).unwrap_or_else(|refusal| {
        let codes: Vec<&str> = refusal
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code.as_str())
            .collect();
        panic!("the effect-bound ReplaceRange is refused: {codes:?}");
    });
    let [output] = success.outputs.as_slice() else {
        panic!("one package");
    };
    let package = decode(&output.artifact.bytes).expect("canonical package");
    let CanonicalValueV1::Bytes(program) = entry(&package, "program") else {
        panic!("program is bytes");
    };
    let program = decode(program).expect("canonical program");
    let profile = entry(&program, "effect_profile");
    assert_eq!(
        entry(profile, "tariff"),
        &CanonicalValueV1::Text("ambyte-tariff/3".to_owned())
    );
    let bound = entry(profile, "bound");
    assert_eq!(
        entry(bound, "form"),
        &CanonicalValueV1::Text("constant".to_owned())
    );
    assert_eq!(
        entry(bound, "units"),
        &CanonicalValueV1::Integer(50_516_401_070)
    );
    assert_eq!(
        entry(&program, "key_declaration"),
        &CanonicalValueV1::Bytes(effect_keys)
    );
}
