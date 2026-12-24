// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The lowerer component boundary judges slot packages (echo#1455).
//!
//! Oracle: `echo_collections_slot::judgment::judge_slot_artifact` with Echo's
//! offer and ceilings, reached through `verify` rather than the module. A
//! mutated support, capability or budget artifact is refused at the boundary
//! with the refusal kind and code that name the failed judgment; an honest
//! one is accepted with no outputs.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code fails loudly"
)]

use echo_collections_slot::judgment::{
    COLLECTIONS_SEMANTICS_DIGEST, ECHO_DPO_2_PROFILE_DIGEST, ECHO_DPO_2_PROFILE_ID,
};
use echo_edict_canonical::{
    decode_canonical_cbor_v1, digest_canonical_value_bytes_v1, encode_canonical_cbor_v1,
    CanonicalValueV1,
};
use echo_edict_provider_lowerer::{
    lower, Artifact, BoundArtifact, Digest, DigestAlgorithm, LoweringRequestV1, ProtocolVersionV1,
    ProviderRefusalKind, ResourceRef, ResponseLimitsV1, SemanticInput, SemanticInputKind,
};

const PROFILE_2: &[u8] = include_bytes!("../resources/target-profile.echo-dpo-2.cbor");
const PACKAGE_ROLE: &str = "collections-slot.package";
const REQUIREMENT_ROLE: &str = "collections-slot.requirement";
const PACKAGE_LABEL: &str = "collections-slot-package";
const REQUIREMENT_LABEL: &str = "collections-slot-requirement";
const PACKAGE_DOMAIN: &str = "ambyte.collections.artifact/v1";
const REQUIREMENT_DOMAIN: &str = "echo.collections-slot-requirement/v1";

const VECTORS: &str =
    include_str!("../../echo-collections-slot/tests/fixtures/slot-artifact-vectors.txt");

fn text(value: &str) -> CanonicalValueV1 {
    CanonicalValueV1::Text(value.to_owned())
}

fn resource(id: &str, digest: &[u8]) -> CanonicalValueV1 {
    CanonicalValueV1::Map(vec![
        (text("id"), text(id)),
        (
            text("digest"),
            CanonicalValueV1::Array(vec![
                text("sha256"),
                CanonicalValueV1::Bytes(digest.to_vec()),
            ]),
        ),
    ])
}

/// Replace every `targetProfile` and every `semantics` resource digest
/// reached under the envelope.
fn retarget(value: &mut CanonicalValueV1, profile: &CanonicalValueV1) {
    match value {
        CanonicalValueV1::Map(entries) => {
            for (key, inner) in entries.iter_mut() {
                if *key == text("targetProfile") {
                    *inner = profile.clone();
                } else {
                    retarget(inner, profile);
                }
            }
        }
        CanonicalValueV1::Array(items) => items.iter_mut().for_each(|i| retarget(i, profile)),
        _ => {}
    }
}

fn artifact(name: &str, profile: &CanonicalValueV1) -> Vec<u8> {
    let line = VECTORS
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .expect("vector is present");
    let bytes = hex::decode(line.split(' ').nth(1).expect("bytes")).expect("hex");
    let mut value = decode_canonical_cbor_v1(&bytes).expect("canonical");
    retarget(&mut value, profile);
    let CanonicalValueV1::Map(entries) = &mut value else {
        panic!("artifact is a map");
    };
    let semantics = entries
        .iter_mut()
        .find(|(k, _)| *k == text("semantics"))
        .map_or_else(|| panic!("semantics"), |(_, v)| v);
    *semantics = CanonicalValueV1::Map(vec![
        (text("id"), text("ambyte.collections/v1")),
        (
            text("digest"),
            CanonicalValueV1::Array(vec![
                text("sha256"),
                CanonicalValueV1::Bytes(COLLECTIONS_SEMANTICS_DIGEST.to_vec()),
            ]),
        ),
    ]);
    encode_canonical_cbor_v1(&value).expect("encodes")
}

fn bound(coordinate: &str, domain: &str, bytes: Vec<u8>) -> BoundArtifact {
    let value = decode_canonical_cbor_v1(&bytes).expect("canonical");
    BoundArtifact {
        reference: ResourceRef {
            coordinate: coordinate.to_owned(),
            digest: Digest {
                algorithm: DigestAlgorithm::Sha256,
                bytes: digest_canonical_value_bytes_v1(domain, &value)
                    .expect("identity")
                    .to_vec(),
            },
        },
        artifact: Artifact {
            domain: domain.to_owned(),
            bytes,
        },
    }
}

fn requirement(features: &[&str], digest: &[u8]) -> Vec<u8> {
    encode_canonical_cbor_v1(&CanonicalValueV1::Map(vec![
        (text("apiVersion"), text("ambyte.collections.artifact/v1")),
        (text("semanticsId"), text("ambyte.collections/v1")),
        (
            text("semanticsDigest"),
            CanonicalValueV1::Bytes(digest.to_vec()),
        ),
        (
            text("features"),
            CanonicalValueV1::Array(features.iter().map(|f| text(f)).collect()),
        ),
    ]))
    .expect("encodes")
}

fn request(package: Vec<u8>, requirement: Vec<u8>) -> LoweringRequestV1 {
    LoweringRequestV1 {
        protocol_version: ProtocolVersionV1 {
            major: 1,
            minor: 0,
            patch: 0,
        },
        core: bound(
            "a.b@1",
            "edict.core.module/v1",
            encode_canonical_cbor_v1(&text("core")).unwrap(),
        ),
        target_profile: bound("echo.dpo@2", "edict.target-profile/v1", PROFILE_2.to_vec()),
        semantic_inputs: vec![
            SemanticInput {
                role: PACKAGE_ROLE.to_owned(),
                kind: SemanticInputKind::Auxiliary(PACKAGE_LABEL.to_owned()),
                artifact: bound("collections.slot@1", PACKAGE_DOMAIN, package),
            },
            SemanticInput {
                role: REQUIREMENT_ROLE.to_owned(),
                kind: SemanticInputKind::Auxiliary(REQUIREMENT_LABEL.to_owned()),
                artifact: bound(
                    "collections.slot.requirement@1",
                    REQUIREMENT_DOMAIN,
                    requirement,
                ),
            },
        ],
        requested_outputs: Vec::new(),
        limits: ResponseLimitsV1 {
            max_output_count: 4,
            max_diagnostic_count: 16,
            max_total_response_bytes: 1 << 20,
        },
    }
}

fn honest() -> Vec<u8> {
    artifact(
        "candidate",
        &resource(ECHO_DPO_2_PROFILE_ID, &ECHO_DPO_2_PROFILE_DIGEST),
    )
}

fn slot_requirement() -> Vec<u8> {
    requirement(&["slot"], &COLLECTIONS_SEMANTICS_DIGEST)
}

fn field<'a>(value: &'a mut CanonicalValueV1, key: &str) -> &'a mut CanonicalValueV1 {
    let CanonicalValueV1::Map(entries) = value else {
        panic!("expected a map holding {key}");
    };
    entries
        .iter_mut()
        .find(|(k, _)| *k == text(key))
        .map_or_else(|| panic!("missing field {key}"), |(_, v)| v)
}

fn edited(edit: impl FnOnce(&mut CanonicalValueV1)) -> Vec<u8> {
    let mut value = decode_canonical_cbor_v1(&honest()).expect("canonical");
    edit(&mut value);
    encode_canonical_cbor_v1(&value).expect("encodes")
}

fn refused(request: LoweringRequestV1) -> (ProviderRefusalKind, String) {
    let refusal = lower(request).expect_err("refused at the boundary");
    (refusal.kind, refusal.diagnostics[0].code.clone())
}

#[test]
fn an_honest_slot_package_is_accepted_with_no_outputs() {
    let success = lower(request(honest(), slot_requirement())).expect("accepted");
    assert!(success.outputs.is_empty());
    assert!(success.diagnostics.is_empty());
}

#[test]
fn a_mutated_support_artifact_is_refused() {
    // The root names another target profile: the offer's support.
    let other = artifact(
        "candidate",
        &resource("echo.dpo@1", &ECHO_DPO_2_PROFILE_DIGEST),
    );
    assert_eq!(
        refused(request(other, slot_requirement())),
        (
            ProviderRefusalKind::UnsupportedTargetProfile,
            "echo.provider.collections-slot.target-profile-mismatch".to_owned()
        )
    );
}

#[test]
fn a_mutated_capability_artifact_is_refused() {
    // The package declares semantics Echo does not offer.
    let bytes = edited(|v| {
        *field(field(v, "semantics"), "digest") = CanonicalValueV1::Array(vec![
            text("sha256"),
            CanonicalValueV1::Bytes(vec![0x44; 32]),
        ]);
    });
    assert_eq!(
        refused(request(bytes, requirement(&["slot"], &[0x44; 32]))),
        (
            ProviderRefusalKind::UnsupportedSemantics,
            "echo.provider.collections-slot.semantics-mismatch".to_owned()
        )
    );
    // A traversal requirement is a feature this codec does not carry.
    let bytes = edited(|v| {
        *field(v, "features") = CanonicalValueV1::Array(vec![text("slot"), text("traversal")]);
    });
    assert_eq!(
        refused(request(
            bytes,
            requirement(&["slot", "traversal"], &COLLECTIONS_SEMANTICS_DIGEST)
        ))
        .0,
        ProviderRefusalKind::InvalidSemanticArtifact
    );
}

#[test]
fn a_mutated_budget_artifact_is_refused() {
    let bytes = edited(|v| {
        *field(field(field(v, "body"), "limits"), "work") = CanonicalValueV1::Integer(4097);
    });
    assert_eq!(
        refused(request(bytes, slot_requirement())),
        (
            ProviderRefusalKind::UnsupportedSemantics,
            "echo.provider.collections-slot.budget-exceeded".to_owned()
        )
    );
}

#[test]
fn a_requirement_the_package_does_not_meet_is_refused() {
    assert_eq!(
        refused(request(honest(), requirement(&["slot"], &[0x44; 32]))),
        (
            ProviderRefusalKind::InvalidSemanticArtifact,
            "echo.provider.collections-slot.artifact-semantics-mismatch".to_owned()
        )
    );
}

#[test]
fn a_package_that_is_not_the_bound_artifact_is_refused() {
    let mut bad = request(honest(), slot_requirement());
    bad.semantic_inputs[0].artifact.reference.digest.bytes = vec![0; 32];
    assert_eq!(refused(bad).0, ProviderRefusalKind::InvalidSemanticArtifact);
}

#[test]
fn a_request_missing_its_requirement_or_asking_for_outputs_is_refused() {
    let mut bad = request(honest(), slot_requirement());
    bad.semantic_inputs.pop();
    assert_eq!(refused(bad).0, ProviderRefusalKind::InvalidSemanticArtifact);
    let mut bad = request(honest(), slot_requirement());
    bad.requested_outputs
        .push(echo_edict_provider_lowerer::LoweringOutputRequest {
            role: "target-ir.echo-dpo".to_owned(),
            kind: echo_edict_provider_lowerer::LoweringOutputKind::TargetIr,
            domain: "edict.target-ir.artifact/v1".to_owned(),
        });
    assert_eq!(refused(bad).0, ProviderRefusalKind::UnsupportedOutputRole);
}

#[test]
fn a_request_for_another_target_profile_is_refused() {
    let mut bad = request(honest(), slot_requirement());
    bad.target_profile = bound(
        "echo.dpo@1",
        "edict.target-profile/v1",
        include_bytes!("../resources/target-profile.echo-dpo.cbor").to_vec(),
    );
    assert_eq!(
        refused(bad).0,
        ProviderRefusalKind::UnsupportedTargetProfile
    );
}

#[test]
fn extra_inputs_or_an_unbound_core_are_refused() {
    let mut extra = request(honest(), slot_requirement());
    // An unrelated input, so that only the total count can refuse it.
    extra.semantic_inputs.push(SemanticInput {
        role: "unrelated".to_owned(),
        kind: SemanticInputKind::Auxiliary("unrelated".to_owned()),
        artifact: extra.semantic_inputs[0].artifact.clone(),
    });
    assert_eq!(
        refused(extra).1,
        "echo.provider.collections-slot.input-count"
    );
    let mut unbound = request(honest(), slot_requirement());
    unbound.core.reference.digest.bytes = vec![0; 32];
    assert_eq!(
        refused(unbound).1,
        "echo.provider.collections-slot.request-binding"
    );
}

/// The codes of every diagnostic of the refusal, in order.
fn refusal_codes(request: LoweringRequestV1) -> Vec<String> {
    lower(request)
        .expect_err("refused at the boundary")
        .diagnostics
        .into_iter()
        .map(|diagnostic| diagnostic.code)
        .collect()
}

#[test]
fn a_failed_binding_names_the_check_that_refused() {
    let mut package = request(honest(), slot_requirement());
    package.semantic_inputs[0].artifact.reference.digest.bytes = vec![0; 32];
    assert_eq!(
        refusal_codes(package),
        [
            "echo.provider.collections-slot.input-binding",
            "echo.provider.collections-slot.input-binding.artifact-binding.digest",
        ]
    );
    let mut core = request(honest(), slot_requirement());
    core.core.artifact.bytes = vec![0xff];
    assert_eq!(
        refusal_codes(core),
        [
            "echo.provider.collections-slot.request-binding",
            "echo.provider.collections-slot.request-binding.artifact-binding.decode",
        ]
    );
}

#[test]
fn an_oversize_input_is_refused_before_its_binding_is_checked() {
    // The bytes neither decode nor match the digest, so a refusal for size
    // shows that the binding was not computed first.
    let oversize = vec![
        0;
        echo_edict_provider_lowerer::collections_slot::MAX_COLLECTIONS_SLOT_ARTIFACT_BYTES
            + 1
    ];
    for (input, code) in [(0, "artifact"), (1, "requirement-shape")] {
        let mut bad = request(honest(), slot_requirement());
        bad.semantic_inputs[input].artifact.artifact.bytes = oversize.clone();
        assert_eq!(
            refused(bad),
            (
                ProviderRefusalKind::InvalidSemanticArtifact,
                format!("echo.provider.collections-slot.{code}")
            )
        );
    }
}

#[test]
fn an_outcome_artifact_for_echo_is_judged_like_any_other_slot_artifact() {
    let outcome = artifact(
        "outcome",
        &resource(ECHO_DPO_2_PROFILE_ID, &ECHO_DPO_2_PROFILE_DIGEST),
    );
    let none = requirement(&[], &COLLECTIONS_SEMANTICS_DIGEST);
    let success = lower(request(outcome.clone(), none)).expect("accepted");
    assert!(success.outputs.is_empty());
    assert_eq!(
        refused(request(outcome, slot_requirement())).1,
        "echo.provider.collections-slot.overdeclared-feature"
    );
}
