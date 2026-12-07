// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Echo judges slot artifacts against its offer, target profile and ceilings.
//!
//! Oracles: the offer must equal Ambyte main 7703c6c4
//! `fixtures/lang/collections-slot/echo-collections-offer.json` byte for byte
//! (rulings W5 and W7). The ceilings and root rule are owner-delegated rulings
//! J3 and J4 on echo#1125. Every case edits one thing in an Echo-targeted
//! artifact made from Ambyte's vectors.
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
use echo_collections_slot::{ArtifactKind, Feature, ResourceRef};
use echo_edict_canonical::{decode_canonical_cbor_v1, encode_canonical_cbor_v1, CanonicalValueV1};

const VECTORS: &str = include_str!("fixtures/slot-artifact-vectors.txt");
const OFFER_FIXTURE: &str = include_str!("fixtures/echo-collections-offer.json");

fn text(value: &str) -> CanonicalValueV1 {
    CanonicalValueV1::Text(value.to_owned())
}

fn resource(id: &str, digest: &[u8; 32]) -> CanonicalValueV1 {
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

/// Replace every `targetProfile` and the envelope's semantic digest.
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

fn field<'a>(value: &'a mut CanonicalValueV1, key: &str) -> &'a mut CanonicalValueV1 {
    let CanonicalValueV1::Map(entries) = value else {
        panic!("expected a map holding {key}");
    };
    entries
        .iter_mut()
        .find(|(k, _)| *k == text(key))
        .map_or_else(|| panic!("missing field {key}"), |(_, v)| v)
}

fn path<'a>(value: &'a mut CanonicalValueV1, keys: &[&str]) -> &'a mut CanonicalValueV1 {
    keys.iter().fold(value, |inner, key| field(inner, key))
}

/// An Echo-targeted artifact from the named vector, after `edit`.
fn echo_artifact(name: &str, edit: impl FnOnce(&mut CanonicalValueV1)) -> Vec<u8> {
    let line = VECTORS
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .expect("vector is present");
    let bytes = hex::decode(line.split(' ').nth(1).expect("bytes")).expect("hex");
    let mut value = decode_canonical_cbor_v1(&bytes).expect("canonical");
    retarget(
        &mut value,
        &resource(ECHO_DPO_2_PROFILE_ID, &ECHO_DPO_2_PROFILE_DIGEST),
    );
    *path(&mut value, &["semantics", "digest"]) = CanonicalValueV1::Array(vec![
        text("sha256"),
        CanonicalValueV1::Bytes(COLLECTIONS_SEMANTICS_DIGEST.to_vec()),
    ]);
    edit(&mut value);
    encode_canonical_cbor_v1(&value).expect("encodes")
}

fn requirement(features: &[&str]) -> ContractHeader {
    ContractHeader {
        api_version: "ambyte.collections.artifact/v1".to_owned(),
        semantics_id: "ambyte.collections/v1".to_owned(),
        semantics_digest: COLLECTIONS_SEMANTICS_DIGEST.to_vec(),
        features: features.iter().map(|f| (*f).to_owned()).collect(),
    }
}

fn judge(
    bytes: &[u8],
    requirement: &ContractHeader,
    offer: &SlotOffer,
) -> Result<ArtifactKind, JudgmentError> {
    judge_slot_artifact(bytes, bytes.len(), requirement, offer, &ECHO_SLOT_CEILINGS)
        .map(|artifact| artifact.kind())
}

#[test]
fn the_offer_renders_byte_exactly_as_ambytes_fixture() {
    assert_eq!(SlotOffer::echo().review_json(), OFFER_FIXTURE);
}

#[test]
fn the_review_rendering_escapes_the_target_profile_id_as_a_json_string() {
    let offer = SlotOffer::new(
        [0; 32],
        vec![Feature::Slot],
        ResourceRef {
            id: "target\"variant\\x\n\u{1}".to_owned(),
            digest: [0; 32],
        },
    );
    let rendered = offer.review_json();
    assert!(
        rendered.contains("\"id\": \"target\\\"variant\\\\x\\n\\u0001\""),
        "the id is JSON-escaped: {rendered}"
    );
}

#[test]
fn an_echo_targeted_candidate_is_considered() {
    let bytes = echo_artifact("candidate", |_| {});
    assert_eq!(
        judge(&bytes, &requirement(&["slot"]), &SlotOffer::echo()),
        Ok(ArtifactKind::Candidate)
    );
}

#[test]
fn an_echo_targeted_reading_is_considered() {
    let bytes = echo_artifact("reading", |_| {});
    assert_eq!(
        judge(&bytes, &requirement(&["slot"]), &SlotOffer::echo()),
        Ok(ArtifactKind::Reading)
    );
}

#[test]
fn a_requirement_with_another_semantic_digest_refuses() {
    let bytes = echo_artifact("candidate", |_| {});
    let mut header = requirement(&["slot"]);
    header.semantics_digest = vec![0x11; 32];
    assert_eq!(
        judge(&bytes, &header, &SlotOffer::echo()),
        Err(JudgmentError::ArtifactSemanticsMismatch)
    );
}

#[test]
fn an_offer_with_another_semantic_digest_refuses() {
    let bytes = echo_artifact("candidate", |_| {});
    let offer = SlotOffer::new(
        [0x22; 32],
        vec![Feature::Slot],
        ResourceRef {
            id: ECHO_DPO_2_PROFILE_ID.to_owned(),
            digest: ECHO_DPO_2_PROFILE_DIGEST,
        },
    );
    assert_eq!(
        judge(&bytes, &requirement(&["slot"]), &offer),
        Err(JudgmentError::SemanticsMismatch)
    );
}

#[test]
fn an_offer_without_slot_refuses() {
    let bytes = echo_artifact("candidate", |_| {});
    let offer = SlotOffer::new(
        COLLECTIONS_SEMANTICS_DIGEST,
        Vec::new(),
        ResourceRef {
            id: ECHO_DPO_2_PROFILE_ID.to_owned(),
            digest: ECHO_DPO_2_PROFILE_DIGEST,
        },
    );
    assert_eq!(
        judge(&bytes, &requirement(&["slot"]), &offer),
        Err(JudgmentError::UnsupportedFeature)
    );
}

#[test]
fn a_requirement_declaring_unused_traversal_refuses() {
    let bytes = echo_artifact("candidate", |_| {});
    assert_eq!(
        judge(
            &bytes,
            &requirement(&["slot", "traversal"]),
            &SlotOffer::echo()
        ),
        Err(JudgmentError::OverdeclaredFeature)
    );
}

#[test]
fn a_requirement_omitting_slot_refuses() {
    let bytes = echo_artifact("candidate", |_| {});
    assert_eq!(
        judge(&bytes, &requirement(&[]), &SlotOffer::echo()),
        Err(JudgmentError::UndeclaredFeature)
    );
}

#[test]
fn a_basis_on_echo_dpo_1_refuses() {
    let bytes = echo_artifact("candidate", |v| {
        retarget(v, &resource("echo.dpo@1", &ECHO_DPO_2_PROFILE_DIGEST));
    });
    assert_eq!(
        judge(&bytes, &requirement(&["slot"]), &SlotOffer::echo()),
        Err(JudgmentError::TargetProfileMismatch)
    );
}

#[test]
fn support_on_another_profile_digest_refuses() {
    let bytes = echo_artifact("reading", |v| {
        retarget(v, &resource(ECHO_DPO_2_PROFILE_ID, &[0x33; 32]));
    });
    assert_eq!(
        judge(&bytes, &requirement(&["slot"]), &SlotOffer::echo()),
        Err(JudgmentError::TargetProfileMismatch)
    );
}

#[test]
fn requests_over_the_ceiling_refuse() {
    let bytes = echo_artifact("candidate", |v| {
        *path(v, &["body", "limits", "requests"]) = CanonicalValueV1::Integer(65);
    });
    assert_eq!(
        judge(&bytes, &requirement(&["slot"]), &SlotOffer::echo()),
        Err(JudgmentError::BudgetExceeded("requests"))
    );
}

#[test]
fn work_over_the_ceiling_refuses() {
    let bytes = echo_artifact("candidate", |v| {
        *path(v, &["body", "limits", "work"]) = CanonicalValueV1::Integer(4097);
    });
    assert_eq!(
        judge(&bytes, &requirement(&["slot"]), &SlotOffer::echo()),
        Err(JudgmentError::BudgetExceeded("work"))
    );
}

#[test]
fn work_used_over_the_declared_limit_refuses_in_the_codec() {
    let bytes = echo_artifact("candidate", |v| {
        *path(v, &["body", "workUsed"]) = CanonicalValueV1::Integer(65);
    });
    let error = judge(&bytes, &requirement(&["slot"]), &SlotOffer::echo()).expect_err("refuses");
    let JudgmentError::Artifact(inner) = error else {
        panic!("expected a codec refusal, got {error:?}");
    };
    assert_eq!(
        inner.kind(),
        echo_collections_slot::SlotArtifactErrorKind::BoundExceeded
    );
}
