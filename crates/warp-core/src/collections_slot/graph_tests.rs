// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The slot kernel over graph-backed state (echo#1677 test plan).
//!
//! Oracle: the in-memory store, which the #1126 suite pins. Every scripted
//! candidate must produce the same outcome and history over the graph.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code fails loudly"
)]

use super::graph::GraphState;
use super::*;
use crate::make_warp_id;

fn root_collection(field: &str) -> SlotCollection {
    SlotCollection::root(field.as_bytes().to_vec())
}

fn doc(key: &str) -> SlotPlace {
    SlotPlace::new(root_collection("docs"), key.as_bytes().to_vec())
}

fn line(owner: &str, key: &str) -> SlotPlace {
    SlotPlace::new(
        SlotCollection::owned(doc(owner), b"lines".to_vec()),
        key.as_bytes().to_vec(),
    )
}

fn authority() -> BTreeSet<SlotCollection> {
    [
        root_collection("docs"),
        SlotCollection::owned(doc("a"), b"lines".to_vec()),
        SlotCollection::owned(doc("b"), b"lines".to_vec()),
    ]
    .into_iter()
    .collect()
}

fn graph_store() -> SlotStore<GraphState> {
    SlotStore::with_state(GraphState::new(make_warp_id("collections-slot-test")))
}

/// A candidate whose claims are what `store` observes now.
fn honest<S: SlotState>(
    store: &SlotStore<S>,
    basis: u64,
    requests: Vec<SlotRequest>,
    id: u8,
) -> SlotCandidate {
    let claims = required_support(&requests)
        .into_iter()
        .map(|key| {
            let claim = store.observe(&key);
            (key, claim)
        })
        .collect();
    SlotCandidate {
        id: [id; 32],
        basis,
        authority: authority(),
        requests,
        claims,
    }
}

fn add(place: SlotPlace, text: &str) -> SlotRequest {
    SlotRequest::Add(place, text.as_bytes().to_vec())
}

/// Steps: (basis behind the current snapshot, requests). Claims are honest at
/// the current state, so a stale basis exercises conflicts, not mismatches.
fn script() -> Vec<(u64, Vec<SlotRequest>)> {
    vec![
        (0, vec![add(doc("a"), "doc")]),
        (1, vec![add(line("a", "x"), "hello")]),
        (2, vec![SlotRequest::Get(line("a", "x"))]),
        (
            2,
            vec![SlotRequest::Replace(line("a", "x"), b"world".to_vec())],
        ),
        (
            3,
            vec![SlotRequest::Replace(line("a", "x"), b"world".to_vec())],
        ),
        (3, vec![add(line("a", "y"), "stale basis")]),
        (3, vec![add(doc("a"), "again")]),
        (3, vec![add(line("b", "z"), "no owner")]),
        (3, vec![SlotRequest::Remove(doc("a"))]),
        (3, vec![add(doc("a"), "dup"), add(doc("a"), "dup")]),
        (3, vec![SlotRequest::Remove(line("a", "x"))]),
        (4, vec![SlotRequest::Remove(doc("a"))]),
        (5, vec![add(doc("b"), "second")]),
        (
            6,
            vec![add(line("b", "q"), "child"), SlotRequest::Get(doc("b"))],
        ),
        (6, vec![SlotRequest::Replace(line("b", "gone"), Vec::new())]),
    ]
}

#[test]
fn the_graph_store_matches_the_memory_store_on_a_scripted_run() {
    let mut memory = SlotStore::new();
    let mut graph = graph_store();
    for (index, (basis, requests)) in script().into_iter().enumerate() {
        let id = u8::try_from(index).unwrap() + 1;
        // Claims come from each store itself; equal state gives equal claims.
        let from_memory = honest(&memory, basis, requests.clone(), id);
        let from_graph = honest(&graph, basis, requests, id);
        assert_eq!(from_memory.claims, from_graph.claims, "step {index} claims");
        let a = memory.admit(&from_memory);
        let b = graph.admit(&from_graph);
        assert_eq!(a, b, "step {index} outcome");
        assert_eq!(memory.snapshot(), graph.snapshot(), "step {index} snapshot");
    }
    assert_eq!(memory.history(), graph.history());
    let refused = memory
        .history()
        .iter()
        .filter(|outcome| matches!(outcome, SlotOutcome::Refused(_)))
        .count();
    assert!(memory.snapshot() >= 4, "the script commits several changes");
    assert!(refused >= 4, "the script refuses several candidates");
}

#[test]
fn committed_values_and_membership_live_in_the_graph() {
    let mut store = graph_store();
    let seed = honest(&store, 0, vec![add(doc("a"), "doc")], 1);
    assert!(matches!(store.admit(&seed), SlotOutcome::Admitted(_)));
    let child = honest(&store, 1, vec![add(line("a", "x"), "hello")], 2);
    assert!(matches!(store.admit(&child), SlotOutcome::Admitted(_)));
    let state = store.state();
    assert_eq!(state.value(&line("a", "x")), Some(b"hello".to_vec()));
    assert_eq!(
        state.members(&doc("a").collection().clone()),
        vec![doc("a")]
    );
    assert_eq!(state.children(&doc("a")), vec![line("a", "x")]);
    let before = state.graph().iter_nodes().count();
    assert!(before >= 3, "slots, facts and the snapshot are graph nodes");
    assert!(
        state
            .graph()
            .iter_edges()
            .any(|(_, edges)| !edges.is_empty()),
        "membership is graph edges"
    );
}

#[test]
fn a_refused_candidate_leaves_the_graph_unchanged() {
    let mut store = graph_store();
    let seed = honest(&store, 0, vec![add(doc("a"), "doc")], 1);
    assert!(matches!(store.admit(&seed), SlotOutcome::Admitted(_)));
    let before = store.state().graph().canonical_state_hash();
    let refused = honest(
        &store,
        1,
        vec![add(line("a", "x"), "ok"), add(line("b", "x"), "no owner")],
        2,
    );
    assert!(matches!(store.admit(&refused), SlotOutcome::Refused(_)));
    assert_eq!(store.state().graph().canonical_state_hash(), before);
    assert_eq!(store.state().value(&line("a", "x")), None);
}

#[test]
fn a_removed_place_keeps_its_version_so_an_absence_claim_conflicts() {
    let mut store = graph_store();
    let seed = honest(&store, 0, vec![add(doc("a"), "doc")], 1);
    store.admit(&seed);
    let remove = honest(&store, 1, vec![SlotRequest::Remove(doc("a"))], 2);
    assert!(matches!(store.admit(&remove), SlotOutcome::Admitted(_)));
    // A reader that observed the slot present at snapshot 1 is now stale.
    let stale = honest(&store, 1, vec![SlotRequest::Get(doc("a"))], 3);
    assert!(
        matches!(store.admit(&stale), SlotOutcome::Refused(r) if r.failure == SlotFailure::Conflict)
    );
}

#[test]
fn an_owner_chain_past_the_depth_bound_does_not_decode() {
    let mut place = doc("root");
    for _ in 0..=graph::MAX_OWNER_DEPTH + 1 {
        place = SlotPlace::new(SlotCollection::owned(place, b"c".to_vec()), b"k".to_vec());
    }
    let mut state = GraphState::new(make_warp_id("collections-slot-depth"));
    state.commit(&SlotCommit {
        snapshot: 1,
        values: vec![(place.clone(), Some(b"v".to_vec()))],
        slots: vec![place.clone()],
        ranges: Vec::new(),
        children: Vec::new(),
    });
    // The cell is stored but refuses to decode: the read is absent, not a
    // recursion over a hostile chain.
    assert_eq!(state.value(&place), None);
    assert_eq!(state.snapshot(), 1);
}
