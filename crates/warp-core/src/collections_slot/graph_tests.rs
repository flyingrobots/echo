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

/// A step's basis that means the store's snapshot when the step runs.
const CURRENT: u64 = u64::MAX;

/// How a step bends an honest candidate.
#[derive(Clone, Copy)]
enum Bend {
    Honest,
    /// No authority at all: refuses `unavailable`.
    NoAuthority,
    /// Every claim partial: refuses `incomplete`.
    Partial,
    /// A basis past the snapshot: refuses `basisMismatch`.
    FutureBasis,
    /// A claim that contradicts state: refuses `basisMismatch`.
    WrongClaim,
}

/// Steps: (basis, bend, requests). Claims are honest at the current state, so
/// a stale basis exercises conflicts, not mismatches.
fn script() -> Vec<(u64, Bend, Vec<SlotRequest>)> {
    use Bend::{FutureBasis, Honest, NoAuthority, Partial, WrongClaim};
    vec![
        (0, Honest, vec![add(doc("a"), "doc")]),
        (1, Honest, vec![add(line("a", "x"), "hello")]),
        (2, Honest, vec![SlotRequest::Get(line("a", "x"))]),
        (
            2,
            Honest,
            vec![SlotRequest::Replace(line("a", "x"), b"world".to_vec())],
        ),
        (
            3,
            Honest,
            vec![SlotRequest::Replace(line("a", "x"), b"world".to_vec())],
        ),
        (3, Honest, vec![add(line("a", "y"), "stale basis")]),
        (3, Honest, vec![add(doc("a"), "again")]),
        (3, Honest, vec![add(line("b", "z"), "no owner")]),
        (3, Honest, vec![SlotRequest::Remove(doc("a"))]),
        (3, Honest, vec![add(doc("a"), "dup"), add(doc("a"), "dup")]),
        (3, NoAuthority, vec![SlotRequest::Get(doc("a"))]),
        (3, Partial, vec![SlotRequest::Get(doc("a"))]),
        (3, FutureBasis, vec![SlotRequest::Get(doc("a"))]),
        (3, WrongClaim, vec![SlotRequest::Get(doc("a"))]),
        (3, Honest, vec![SlotRequest::Remove(line("a", "x"))]),
        (4, Honest, vec![SlotRequest::Remove(doc("a"))]),
        // Re-adding a tombstoned place, and a stale reader of its absence.
        (5, Honest, vec![add(doc("a"), "reborn")]),
        (5, Honest, vec![SlotRequest::Get(doc("a"))]),
        (6, Honest, vec![add(doc("b"), "second")]),
        (
            7,
            Honest,
            vec![add(line("b", "q"), "child"), SlotRequest::Get(doc("b"))],
        ),
        (7, Honest, vec![SlotRequest::Remove(doc("b"))]),
        (
            CURRENT,
            Honest,
            vec![SlotRequest::Replace(line("a", "gone"), Vec::new())],
        ),
    ]
}

fn bend<S: SlotState>(
    store: &SlotStore<S>,
    basis: u64,
    how: Bend,
    requests: Vec<SlotRequest>,
    id: u8,
) -> SlotCandidate {
    let basis = if basis == CURRENT {
        store.snapshot()
    } else {
        basis
    };
    let mut candidate = honest(store, basis, requests, id);
    match how {
        Bend::Honest => {}
        Bend::NoAuthority => candidate.authority.clear(),
        Bend::Partial => {
            for (_, claim) in &mut candidate.claims {
                *claim = SlotClaim::Partial;
            }
        }
        Bend::FutureBasis => candidate.basis = store.snapshot() + 5,
        Bend::WrongClaim => {
            for (_, claim) in &mut candidate.claims {
                *claim = SlotClaim::Present(b"never stored".to_vec());
            }
        }
    }
    candidate
}

/// Every key the script can touch: versions, members and children must agree.
fn assert_states_agree(memory: &SlotStore, graph: &SlotStore<GraphState>, step: usize) {
    let places = [
        doc("a"),
        doc("b"),
        line("a", "x"),
        line("a", "y"),
        line("b", "q"),
        line("b", "z"),
        line("a", "gone"),
    ];
    for place in &places {
        for key in [
            SupportKey::Slot(place.clone()),
            SupportKey::Owner(place.clone()),
            SupportKey::Children(place.clone()),
        ] {
            assert_eq!(
                memory.state().version(&key),
                graph.state().version(&key),
                "step {step} version of {key:?}"
            );
        }
        assert_eq!(
            memory.state().value(place),
            graph.state().value(place),
            "step {step} value of {place:?}"
        );
        assert_eq!(
            memory.state().children(place),
            graph.state().children(place),
            "step {step} children of {place:?}"
        );
    }
    for collection in [
        root_collection("docs"),
        SlotCollection::owned(doc("a"), b"lines".to_vec()),
        SlotCollection::owned(doc("b"), b"lines".to_vec()),
    ] {
        let key = SupportKey::Range(collection.clone());
        assert_eq!(
            memory.state().version(&key),
            graph.state().version(&key),
            "step {step} range version"
        );
        assert_eq!(
            memory.state().members(&collection),
            graph.state().members(&collection),
            "step {step} members"
        );
    }
}

#[test]
fn the_graph_store_matches_the_memory_store_on_a_scripted_run() {
    let mut memory = SlotStore::new();
    let mut graph = graph_store();
    for (index, (basis, how, requests)) in script().into_iter().enumerate() {
        let id = u8::try_from(index).unwrap() + 1;
        // Claims come from each store itself; equal state gives equal claims.
        let from_memory = bend(&memory, basis, how, requests.clone(), id);
        let from_graph = bend(&graph, basis, how, requests, id);
        assert_eq!(from_memory.claims, from_graph.claims, "step {index} claims");
        let hash_before = graph.state().graph().canonical_state_hash();
        let a = memory.admit(&from_memory);
        let b = graph.admit(&from_graph);
        assert_eq!(a, b, "step {index} outcome");
        if matches!(b, SlotOutcome::Refused(_)) {
            assert_eq!(
                graph.state().graph().canonical_state_hash(),
                hash_before,
                "step {index} refusal changed the graph"
            );
        }
        assert_eq!(memory.snapshot(), graph.snapshot(), "step {index} snapshot");
        assert_states_agree(&memory, &graph, index);
    }
    assert_eq!(memory.history(), graph.history());
    let codes: BTreeSet<_> = graph
        .history()
        .iter()
        .filter_map(|outcome| match outcome {
            SlotOutcome::Refused(refusal) => Some(refusal.failure.code()),
            SlotOutcome::Admitted(_) => None,
        })
        .collect();
    for code in [
        "alreadyPresent",
        "basisMismatch",
        "conflict",
        "duplicateMutation",
        "incomplete",
        "notEmpty",
        "notFound",
        "ownerMissing",
        "unavailable",
    ] {
        assert!(codes.contains(code), "the script never refuses {code}");
    }
}

#[test]
fn a_change_at_the_last_snapshot_refuses_model_bound_over_both_stores() {
    fn run<S: SlotState>(mut store: SlotStore<S>) -> SlotOutcome {
        store.state.commit(&SlotCommit {
            snapshot: u64::MAX,
            values: Vec::new(),
            slots: Vec::new(),
            ranges: Vec::new(),
            children: Vec::new(),
        });
        let candidate = honest(&store, u64::MAX, vec![add(doc("a"), "doc")], 1);
        store.admit(&candidate)
    }
    let memory = run(SlotStore::new());
    let graph = run(graph_store());
    assert_eq!(memory, graph);
    assert!(matches!(memory, SlotOutcome::Refused(r) if r.failure == SlotFailure::ModelBound));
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

/// A place whose owner chain is `owners` deep.
fn chain(owners: usize) -> SlotPlace {
    let mut place = doc("root");
    for _ in 0..owners {
        place = SlotPlace::new(SlotCollection::owned(place, b"c".to_vec()), b"k".to_vec());
    }
    place
}

#[test]
fn an_owner_chain_at_the_bound_is_admitted_and_one_past_it_is_refused() {
    let at_bound = chain(MAX_OWNER_DEPTH);
    let past_bound = chain(MAX_OWNER_DEPTH + 1);
    let mut memory = SlotStore::new();
    let mut graph = graph_store();
    for place in [&at_bound, &past_bound] {
        // Authority over the deep collection, and honest claims: only depth
        // can refuse. The owners are absent, so a depth-64 add is refused
        // `ownerMissing`; a get on the absent place reads under its owner.
        let request = vec![SlotRequest::Get(place.clone())];
        let mut candidate = honest(&memory, 0, request, 1);
        candidate.authority.insert(place.collection.clone());
        let a = memory.admit(&candidate);
        let b = graph.admit(&candidate);
        assert_eq!(a, b);
        if place == &past_bound {
            assert!(matches!(a, SlotOutcome::Refused(r) if r.failure == SlotFailure::ModelBound));
        } else {
            // At the bound the depth check passes: the refusal, if any, is a
            // later check's (the owner chain is absent).
            assert!(!matches!(&a, SlotOutcome::Refused(r) if r.failure == SlotFailure::ModelBound));
        }
    }
    // Store a cell at the bound directly and read it back through the graph:
    // the decoder accepts exactly the depth the kernel admits.
    let mut state = GraphState::new(make_warp_id("collections-slot-bound"));
    state.commit(&SlotCommit {
        snapshot: 1,
        values: vec![(at_bound.clone(), Some(b"v".to_vec()))],
        slots: vec![at_bound.clone()],
        ranges: Vec::new(),
        children: Vec::new(),
    });
    assert_eq!(state.value(&at_bound), Some(b"v".to_vec()));
}

#[test]
fn a_stored_cell_that_does_not_decode_reads_as_absent() {
    let place = chain(MAX_OWNER_DEPTH + 2);
    let mut state = GraphState::new(make_warp_id("collections-slot-depth"));
    // Below the kernel: a commit the kernel would have refused.
    state.commit(&SlotCommit {
        snapshot: 1,
        values: vec![(place.clone(), Some(b"v".to_vec()))],
        slots: vec![place.clone()],
        ranges: Vec::new(),
        children: Vec::new(),
    });
    assert_eq!(state.value(&place), None);
    assert_eq!(state.snapshot(), 1);
}

#[test]
fn a_racing_child_or_owner_invalidates_the_other_membership_candidate() {
    use super::membership::MembershipError;
    let capacities = authority().into_iter().map(|c| (c, 1)).collect();
    for parent_first in [true, false] {
        let mut store = graph_store();
        let seed = honest(&store, 0, vec![add(doc("a"), "a")], 0);
        assert!(matches!(store.admit(&seed), SlotOutcome::Admitted(_)));
        let remove = honest(
            &store,
            store.snapshot(),
            vec![SlotRequest::Remove(doc("a"))],
            1,
        );
        let add_child = honest(&store, store.snapshot(), vec![add(line("a", "x"), "x")], 2);
        let (winner, stale, key) = if parent_first {
            (remove, add_child, SupportKey::Owner(doc("a")))
        } else {
            (add_child, remove, SupportKey::Children(doc("a")))
        };
        store.validate_membership(&stale, &capacities).unwrap();
        store.validate_membership(&winner, &capacities).unwrap();
        assert!(matches!(store.admit(&winner), SlotOutcome::Admitted(_)));
        let snapshot = store.snapshot();
        assert_eq!(
            store.validate_membership(&stale, &capacities),
            Err(MembershipError::Slot(
                SlotFailure::Conflict,
                SlotSubject::Support(key)
            ))
        );
        assert_eq!(store.snapshot(), snapshot);
    }
}
