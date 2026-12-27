// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! Oracle: Ambyte membership proposal normalization and aggregate rules.

use super::*;
use crate::collections_slot::membership::MembershipError;
use SlotRequest::{Add, Get, Remove, Replace};

fn validate(
    store: &SlotStore,
    requests: Vec<SlotRequest>,
    capacity: u64,
) -> Result<Vec<(SlotPlace, SlotEffect)>, MembershipError> {
    let candidate = honest(store, requests, 7);
    let limits = full_authority()
        .into_iter()
        .map(|c| (c, capacity))
        .collect();
    store
        .validate_membership(&candidate, &limits)
        .map(|plan| plan.effects)
}

#[test]
fn last_slot_is_shared_by_all_adds() {
    let store = seeded();
    for capacity in 1..=4 {
        for adds in 1..=4 {
            let requests: Vec<_> = (0..adds)
                .map(|n| Add(doc(&n.to_string()), value("a")))
                .collect();
            for order in [requests.clone(), requests.into_iter().rev().collect()] {
                let result = validate(&store, order, capacity);
                if adds + 1 > capacity {
                    assert_eq!(
                        result,
                        Err(MembershipError::Capacity(root_collection("docs")))
                    );
                } else {
                    assert_eq!(result.unwrap().len() as u64, adds);
                }
            }
        }
    }
}

#[test]
fn full_exchange_uses_final_count_and_canonical_order() {
    let store = seeded();
    let add = Add(line("a", "z"), value("x"));
    let remove = Remove(line("a", "x"));
    for requests in [vec![add.clone(), remove.clone()], vec![remove, add]] {
        assert_eq!(
            validate(&store, requests, 1).unwrap(),
            vec![
                (line("a", "x"), SlotEffect::Removed),
                (line("a", "z"), SlotEffect::Inserted)
            ]
        );
    }
}

#[test]
fn draining_children_cannot_make_snapshot_owner_empty() {
    let store = seeded();
    let mut requests = vec![Remove(line("a", "x")), Remove(doc("a"))];
    for _ in 0..2 {
        assert_eq!(
            validate(&store, requests.clone(), 1),
            Err(MembershipError::Slot(
                SlotFailure::NotEmpty,
                SlotSubject::Place(doc("a"))
            ))
        );
        requests.reverse();
    }
}

#[test]
fn owner_must_exist_before_and_survive_after() {
    let mut store = SlotStore::new();
    let add = Add(doc("a"), value("doc"));
    let child = Add(line("a", "x"), value("hi"));
    assert_eq!(
        validate(&store, vec![add.clone(), child.clone()], 1),
        Err(MembershipError::Slot(
            SlotFailure::Unavailable,
            SlotSubject::Place(doc("a"))
        ))
    );
    let seed = honest(&store, vec![add], 1);
    receipt(&store.admit(&seed));
    for req in [
        vec![Remove(doc("a")), child.clone()],
        vec![child, Remove(doc("a"))],
    ] {
        assert_eq!(
            validate(&store, req, 1),
            Err(MembershipError::OwnerSurvival(line("a", "x")))
        );
    }
}

#[test]
fn no_read_your_writes_and_payload_never_owns_children() {
    let store = seeded();
    let c = honest(
        &store,
        vec![
            Replace(doc("a"), vec![]),
            Get(doc("a")),
            Replace(line("a", "x"), value("hello")),
        ],
        3,
    );
    let plan = store
        .validate_membership(
            &c,
            &[
                (root_collection("docs"), 1),
                (line("a", "x").collection().clone(), 1),
            ]
            .into_iter()
            .collect(),
        )
        .unwrap();
    assert_eq!(
        plan.reads,
        vec![(doc("a"), SlotObservation::Present(value("doc")))]
    );
    assert_eq!(
        plan.effects,
        vec![
            (doc("a"), SlotEffect::Replaced),
            (line("a", "x"), SlotEffect::Unchanged)
        ]
    );
}

#[test]
fn failed_destination_preserves_source_and_duplicate_beats_capacity() {
    let store = seeded();
    let source = line("a", "x");
    let dest = doc("b");
    let requests = vec![Remove(source.clone()), Add(dest.clone(), value("hello"))];
    assert_eq!(
        validate(&store, requests.clone(), 1),
        Err(MembershipError::Capacity(root_collection("docs")))
    );
    assert_eq!(store.state().value(&source), Some(value("hello")));
    let alias = SlotPlace::new(root_collection("docs"), value("b"));
    assert_eq!(
        validate(&store, [requests, vec![Remove(alias)]].concat(), 1),
        Err(MembershipError::Slot(
            SlotFailure::DuplicateMutation,
            SlotSubject::Place(dest)
        ))
    );
}

#[test]
fn restock_retains_authoritative_keys_and_one_net_count() {
    use crate::collections_slot::membership::Aggregate;
    // Ambyte Restock: read, add, replace the owner, remove and read again.
    let store = seeded();
    let fresh = line("a", "y");
    let gone = line("a", "x");
    let candidate = honest(
        &store,
        vec![
            Get(fresh.clone()),
            Get(doc("a")),
            Get(gone.clone()),
            Add(fresh.clone(), value("x")),
            Replace(doc("a"), value("x")),
            Remove(gone.clone()),
            Get(fresh.clone()),
            Get(gone.clone()),
        ],
        4,
    );
    let limits = full_authority().into_iter().map(|c| (c, 1)).collect();
    let plan = store.validate_membership(&candidate, &limits).unwrap();
    assert_eq!(plan.candidate, candidate.id);
    assert_eq!(plan.snapshot, store.snapshot());
    assert_eq!(
        plan.aggregates,
        vec![Aggregate {
            collection: fresh.collection().clone(),
            before: 1,
            removed: 1,
            added: 1,
            after: 1,
            capacity: 1
        }]
    );
    assert_eq!(
        plan.effects,
        vec![
            (doc("a"), SlotEffect::Replaced),
            (gone.clone(), SlotEffect::Removed),
            (fresh.clone(), SlotEffect::Inserted)
        ]
    );
    let absent = (fresh, SlotObservation::Absent);
    let present = (gone, SlotObservation::Present(value("hello")));
    assert_eq!(
        plan.reads,
        vec![
            absent.clone(),
            (doc("a"), SlotObservation::Present(value("doc"))),
            present.clone(),
            absent,
            present
        ]
    );
}

#[test]
fn a_payload_cannot_represent_an_owner_as_childless() {
    let store = seeded();
    let mut proposal = honest(
        &store,
        vec![Remove(doc("a")), Add(doc("b"), value("doc"))],
        5,
    );
    let children = SupportKey::Children(doc("a"));
    for (key, claim) in &mut proposal.claims {
        if *key == children {
            *claim = SlotClaim::Members(0);
        }
    }
    let limits = full_authority().into_iter().map(|c| (c, 1)).collect();
    assert_eq!(
        store.validate_membership(&proposal, &limits),
        Err(MembershipError::Slot(
            SlotFailure::BasisMismatch,
            SlotSubject::Support(children)
        ))
    );
    assert_eq!(store.state().value(&line("a", "x")), Some(value("hello")));
}

#[test]
fn missing_owner_subject_is_independent_of_request_order() {
    let store = SlotStore::new();
    for first in [Add(line("a", "x"), value("one")), Get(line("a", "x"))] {
        let second = Add(line("b", "y"), value("two"));
        for requests in [vec![first.clone(), second.clone()], vec![second, first]] {
            assert_eq!(
                validate(&store, requests, 1),
                Err(MembershipError::Slot(
                    SlotFailure::Unavailable,
                    SlotSubject::Place(doc("a")),
                ))
            );
        }
    }
}

#[test]
fn large_membership_mutations_only_plan_effects() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    const PAYLOAD_SIZE: usize = 64 * 1024;
    let mut store = seeded();
    let buffered = Arc::new(AtomicUsize::new(0));
    store.buffered_bytes = Some(Arc::clone(&buffered));
    let snapshot = store.snapshot();
    let add = Add(doc("b"), vec![1; PAYLOAD_SIZE]);
    let replace = Replace(doc("a"), vec![2; PAYLOAD_SIZE]);
    // Calibrate the overlay copy counter against normal slot preparation.
    let candidate = honest(&store, vec![add.clone(), replace.clone()], 8);
    let (outcome, _) = store.prepare(&candidate);
    receipt(&outcome);
    assert_eq!(buffered.swap(0, Ordering::Relaxed), 2 * PAYLOAD_SIZE);

    assert_eq!(
        validate(&store, vec![add, replace], 2).unwrap(),
        vec![
            (doc("a"), SlotEffect::Replaced),
            (doc("b"), SlotEffect::Inserted),
        ]
    );
    assert_eq!(buffered.load(Ordering::Relaxed), 0);
    assert_eq!(store.snapshot(), snapshot);
    assert_eq!(store.state().value(&doc("a")), Some(value("doc")));
    assert_eq!(store.state().value(&doc("b")), None);
}
