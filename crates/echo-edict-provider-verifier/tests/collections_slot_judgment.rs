// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The verifier judges slot artifacts with Echo's offer and ceilings (echo#1125).
//!
//! Oracle: `echo_collections_slot::judgment::judge_slot_artifact` with
//! `SlotOffer::echo()` and `ECHO_SLOT_CEILINGS`. The verifier and lowerer
//! must reach its verdict on the same bytes (ruling J1).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code fails loudly"
)]

use echo_collections_slot::judgment::{
    judge_slot_artifact, ContractHeader, JudgmentError, SlotOffer, COLLECTIONS_SEMANTICS_DIGEST,
    ECHO_DPO_2_PROFILE_DIGEST, ECHO_DPO_2_PROFILE_ID, ECHO_SLOT_CEILINGS,
};
use echo_collections_slot::SlotArtifactErrorKind;
use echo_edict_canonical::{decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1};
use echo_edict_provider_verifier::collections_slot::{
    judge_collections_slot_artifact, MAX_COLLECTIONS_SLOT_ARTIFACT_BYTES,
};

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

fn slot_requirement() -> ContractHeader {
    ContractHeader {
        api_version: "ambyte.collections.artifact/v1".to_owned(),
        semantics_id: "ambyte.collections/v1".to_owned(),
        semantics_digest: COLLECTIONS_SEMANTICS_DIGEST.to_vec(),
        features: vec!["slot".to_owned()],
    }
}

fn verdicts_agree(bytes: &[u8]) {
    let shared = judge_slot_artifact(
        bytes,
        MAX_COLLECTIONS_SLOT_ARTIFACT_BYTES,
        &slot_requirement(),
        &SlotOffer::echo(),
        &ECHO_SLOT_CEILINGS,
    );
    assert_eq!(
        judge_collections_slot_artifact(bytes, &slot_requirement()),
        shared
    );
}

#[test]
fn an_echo_targeted_candidate_is_considered() {
    let bytes = artifact(
        "candidate",
        &resource(ECHO_DPO_2_PROFILE_ID, &ECHO_DPO_2_PROFILE_DIGEST),
    );
    assert!(judge_collections_slot_artifact(&bytes, &slot_requirement()).is_ok());
    verdicts_agree(&bytes);
}

#[test]
fn a_candidate_for_another_profile_is_refused() {
    let bytes = artifact(
        "candidate",
        &resource("echo.dpo@1", &ECHO_DPO_2_PROFILE_DIGEST),
    );
    assert_eq!(
        judge_collections_slot_artifact(&bytes, &slot_requirement()).map(|_| ()),
        Err(JudgmentError::TargetProfileMismatch)
    );
    verdicts_agree(&bytes);
}

#[test]
fn a_reading_with_a_mutated_profile_digest_is_refused() {
    let bytes = artifact("reading", &resource(ECHO_DPO_2_PROFILE_ID, &[0x33; 32]));
    assert_eq!(
        judge_collections_slot_artifact(&bytes, &slot_requirement()).map(|_| ()),
        Err(JudgmentError::TargetProfileMismatch)
    );
    verdicts_agree(&bytes);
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

/// An Echo-targeted artifact from the named vector, after `edit`.
fn edited(name: &str, edit: impl FnOnce(&mut CanonicalValueV1)) -> Vec<u8> {
    let bytes = artifact(
        name,
        &resource(ECHO_DPO_2_PROFILE_ID, &ECHO_DPO_2_PROFILE_DIGEST),
    );
    let mut value = decode_canonical_cbor_v1(&bytes).expect("canonical");
    edit(&mut value);
    encode_canonical_cbor_v1(&value).expect("encodes")
}

fn judged(bytes: &[u8], requirement: &ContractHeader) -> Result<(), JudgmentError> {
    let verdict = judge_collections_slot_artifact(bytes, requirement).map(|_| ());
    let shared = judge_slot_artifact(
        bytes,
        MAX_COLLECTIONS_SLOT_ARTIFACT_BYTES,
        requirement,
        &SlotOffer::echo(),
        &ECHO_SLOT_CEILINGS,
    )
    .map(|_| ());
    assert_eq!(verdict, shared);
    verdict
}

#[test]
fn a_requirement_with_another_semantic_digest_is_refused() {
    let bytes = edited("candidate", |_| {});
    let mut requirement = slot_requirement();
    requirement.semantics_digest = vec![0x44; 32];
    assert_eq!(
        judged(&bytes, &requirement),
        Err(JudgmentError::ArtifactSemanticsMismatch)
    );
}

#[test]
fn semantics_echo_does_not_offer_are_refused() {
    let bytes = edited("candidate", |v| {
        *field(field(v, "semantics"), "digest") = CanonicalValueV1::Array(vec![
            text("sha256"),
            CanonicalValueV1::Bytes(vec![0x44; 32]),
        ]);
    });
    let mut requirement = slot_requirement();
    requirement.semantics_digest = vec![0x44; 32];
    assert_eq!(
        judged(&bytes, &requirement),
        Err(JudgmentError::SemanticsMismatch)
    );
}

#[test]
fn a_traversal_artifact_is_refused_as_unsupported() {
    let bytes = edited("candidate", |v| {
        *field(v, "features") = CanonicalValueV1::Array(vec![text("slot"), text("traversal")]);
    });
    let mut requirement = slot_requirement();
    requirement.features = vec!["slot".to_owned(), "traversal".to_owned()];
    // This codec carries only `slot`, so a traversal artifact is refused
    // as an unsupported feature before the offer is consulted.
    let refusal = judged(&bytes, &requirement).expect_err("refused");
    let JudgmentError::Artifact(error) = refusal else {
        panic!("expected the codec's refusal, got {refusal:?}");
    };
    assert_eq!(error.kind(), SlotArtifactErrorKind::UnsupportedFeature);
}

#[test]
fn a_limit_over_echos_ceiling_is_refused() {
    let bytes = edited("candidate", |v| {
        *field(field(field(v, "body"), "limits"), "work") = CanonicalValueV1::Integer(4097);
    });
    assert_eq!(
        judged(&bytes, &slot_requirement()),
        Err(JudgmentError::BudgetExceeded("work"))
    );
}
