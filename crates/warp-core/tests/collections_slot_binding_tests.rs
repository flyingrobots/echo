// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Decoded slot candidates bind to the warp-core slot kernel (echo#1452).
//!
//! Oracle: Ambyte's candidate vector (copied in `echo-collections-slot`),
//! with its support evidence rewritten into Echo's slot claim type, and the
//! binding rulings recorded on echo#1452.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code fails loudly"
)]

use std::collections::BTreeSet;

use echo_collections_slot::{RootOccurrence, SlotArtifact};
use echo_edict_canonical::{encode_canonical_cbor_v1, CanonicalValueV1 as V};
use warp_core::collections_slot::binding::{SlotBinding, SlotBindingError};
use warp_core::collections_slot::{
    required_support, SlotCandidate, SlotClaim, SlotOutcome, SlotRequest, SlotStore, SupportKey,
};

#[path = "support/slot_fixture.rs"]
mod slot_fixture;
use slot_fixture::*;

fn refusal(value: &V, binding_for: &SlotArtifact) -> SlotBindingError {
    let artifact = decode(value);
    binding(binding_for)
        .candidate(&artifact)
        .expect_err("binding must refuse")
}

/// A store at snapshot 1 where `docs/1` holds the owner value.
fn seeded_store(bound: &SlotCandidate) -> SlotStore {
    let owner = bound.requests[0]
        .place()
        .collection()
        .owner()
        .expect("owned")
        .clone();
    let mut store = SlotStore::new();
    let requests = vec![SlotRequest::Add(
        owner.clone(),
        encode_canonical_cbor_v1(&owner_value()).expect("encodes"),
    )];
    let claims = required_support(&requests)
        .into_iter()
        .map(|key| {
            let claim = store.observe(&key);
            (key, claim)
        })
        .collect();
    let seed = SlotCandidate {
        id: [0; 32],
        basis: 0,
        authority: BTreeSet::from([owner.collection().clone()]),
        requests,
        claims,
    };
    assert!(matches!(store.admit(&seed), SlotOutcome::Admitted(_)));
    store
}

#[test]
fn the_echo_profile_golden_candidate_binds_admits_and_reads_back() {
    let artifact = decode(&echo_candidate(1));
    let bound = binding(&artifact).candidate(&artifact).expect("binds");
    assert_eq!(bound.id, *artifact.digest());
    assert_eq!(bound.basis, 1);
    let mut store = seeded_store(&bound);

    let outcome = store.admit(&bound);

    assert!(matches!(outcome, SlotOutcome::Admitted(_)), "{outcome:?}");
    let SlotRequest::Add(place, written) = &bound.requests[0] else {
        panic!("expected the bound add");
    };
    assert_eq!(
        store.observe(&SupportKey::Slot(place.clone())),
        SlotClaim::Present(written.clone())
    );
}

#[test]
fn authority_comes_from_the_binding_not_the_artifact() {
    let artifact = decode(&echo_candidate(1));
    let mut narrow = SlotBinding::new(
        binding(&artifact).namespace().clone(),
        binding(&artifact).root().clone(),
    );
    let full = binding(&artifact).candidate(&artifact).expect("binds");
    let docs = full.requests[0]
        .place()
        .collection()
        .owner()
        .expect("owned")
        .collection()
        .clone();
    narrow.grant(docs);
    let bound = narrow.candidate(&artifact).expect("binds");
    let mut store = seeded_store(&bound);

    let outcome = store.admit(&bound);

    let SlotOutcome::Refused(refusal) = outcome else {
        panic!("expected a refusal");
    };
    assert_eq!(refusal.failure.code(), "unavailable");
}

#[test]
fn a_foreign_namespace_refuses() {
    let artifact = decode(&echo_candidate(1));
    let mut other = binding(&artifact);
    let mut namespace = other.namespace().clone();
    namespace.id.push_str("-other");
    let foreign = SlotBinding::new(namespace, other.root().clone());
    other = foreign;
    assert_eq!(
        other.candidate(&artifact).expect_err("refuses"),
        SlotBindingError::ForeignNamespace
    );
}

#[test]
fn a_foreign_root_refuses() {
    let artifact = decode(&echo_candidate(1));
    let mut root: RootOccurrence = binding(&artifact).root().clone();
    root.world = b"other".to_vec();
    let foreign = SlotBinding::new(binding(&artifact).namespace().clone(), root);
    assert_eq!(
        foreign.candidate(&artifact).expect_err("refuses"),
        SlotBindingError::ForeignRoot
    );
}

#[test]
fn a_snapshot_that_is_not_eight_bytes_refuses() {
    let reference = decode(&echo_candidate(1));
    let mut value = echo_candidate(1);
    *field(field(field(&mut value, "body"), "basis"), "snapshot") = V::Bytes(b"s1".to_vec());
    assert_eq!(refusal(&value, &reference), SlotBindingError::Snapshot);
}

#[test]
fn ambyte_test_evidence_is_not_an_echo_claim() {
    let reference = decode(&echo_candidate(1));
    let mut value = golden("candidate");
    *field(field(field(&mut value, "body"), "basis"), "snapshot") =
        V::Bytes(1_u64.to_be_bytes().to_vec());
    assert_eq!(refusal(&value, &reference), SlotBindingError::ClaimType);
}

#[test]
fn a_claim_form_that_does_not_fit_its_kind_refuses() {
    let reference = decode(&echo_candidate(1));
    let mut value = echo_candidate(1);
    for fact in items(field(field(&mut value, "body"), "support")) {
        if *field(fact, "kind") == text("range") {
            *field(fact, "evidence") = claim(form("absent", None));
        }
    }
    assert_eq!(refusal(&value, &reference), SlotBindingError::ClaimShape);
}

#[test]
fn a_reading_is_not_a_candidate() {
    let reference = decode(&echo_candidate(1));
    assert_eq!(
        refusal(&golden("reading"), &reference),
        SlotBindingError::NotACandidate
    );
}
