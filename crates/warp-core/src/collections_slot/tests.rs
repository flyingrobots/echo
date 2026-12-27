// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! The specified outcomes of slot admission (echo#1126 test plan).
//!
//! Oracle: the refusal precedence and outcome table recorded on echo#1126,
//! which follow Ambyte's `collections-wire-v1.md` codes and rulings W1/W2.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code fails loudly"
)]

use super::*;

fn root_collection(field: &str) -> SlotCollection {
    SlotCollection::root(field.as_bytes().to_vec())
}

fn doc(key: &str) -> SlotPlace {
    SlotPlace::new(root_collection("docs"), key.as_bytes().to_vec())
}

/// A line slot owned by document `owner`.
fn line(owner: &str, key: &str) -> SlotPlace {
    SlotPlace::new(
        SlotCollection::owned(doc(owner), b"lines".to_vec()),
        key.as_bytes().to_vec(),
    )
}

fn value(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

/// Authority over every collection the tests use.
fn full_authority() -> BTreeSet<SlotCollection> {
    [
        root_collection("docs"),
        SlotCollection::owned(doc("a"), b"lines".to_vec()),
        SlotCollection::owned(doc("b"), b"lines".to_vec()),
    ]
    .into_iter()
    .collect()
}

/// A candidate whose claims are what `store` observes now: an honest producer.
fn honest(store: &SlotStore, requests: Vec<SlotRequest>, id: u8) -> SlotCandidate {
    let claims = required_support(&requests)
        .into_iter()
        .map(|key| {
            let claim = store.observe(&key);
            (key, claim)
        })
        .collect();
    SlotCandidate {
        id: [id; 32],
        basis: store.snapshot(),
        authority: full_authority(),
        requests,
        claims,
    }
}

/// A store holding document `a` with line `x` = "hello".
fn seeded() -> SlotStore {
    let mut store = SlotStore::new();
    let seed = honest(&store, vec![SlotRequest::Add(doc("a"), value("doc"))], 1);
    assert!(matches!(store.admit(&seed), SlotOutcome::Admitted(_)));
    let seed = honest(
        &store,
        vec![SlotRequest::Add(line("a", "x"), value("hello"))],
        2,
    );
    assert!(matches!(store.admit(&seed), SlotOutcome::Admitted(_)));
    store
}

fn refusal(outcome: &SlotOutcome) -> (SlotFailure, SlotSubject) {
    match outcome {
        SlotOutcome::Refused(refused) => (refused.failure, refused.subject.clone()),
        SlotOutcome::Admitted(receipt) => panic!("expected a refusal, got {receipt:?}"),
    }
}

fn receipt(outcome: &SlotOutcome) -> &SlotReceipt {
    match outcome {
        SlotOutcome::Admitted(receipt) => receipt,
        SlotOutcome::Refused(refused) => panic!("expected admission, got {refused:?}"),
    }
}

#[test]
fn a_present_get_reads_its_value() {
    let mut store = seeded();
    let candidate = honest(&store, vec![SlotRequest::Get(line("a", "x"))], 3);
    let outcome = store.admit(&candidate);
    assert_eq!(
        receipt(&outcome).reads,
        vec![(line("a", "x"), SlotObservation::Present(value("hello")))]
    );
}

#[test]
fn an_absent_get_reads_absent() {
    let mut store = seeded();
    let candidate = honest(&store, vec![SlotRequest::Get(line("a", "y"))], 3);
    let outcome = store.admit(&candidate);
    assert_eq!(
        receipt(&outcome).reads,
        vec![(line("a", "y"), SlotObservation::Absent)]
    );
}

#[test]
fn a_get_under_a_missing_owner_is_unavailable_on_the_owner() {
    let mut store = seeded();
    let candidate = honest(&store, vec![SlotRequest::Get(line("b", "x"))], 3);
    let outcome = store.admit(&candidate);
    assert_eq!(
        refusal(&outcome),
        (SlotFailure::Unavailable, SlotSubject::Place(doc("b")))
    );
}

#[test]
fn a_mutation_under_a_missing_owner_refuses_owner_missing() {
    let mut store = seeded();
    let candidate = honest(
        &store,
        vec![SlotRequest::Add(line("b", "x"), value("v"))],
        3,
    );
    let outcome = store.admit(&candidate);
    assert_eq!(
        refusal(&outcome),
        (
            SlotFailure::OwnerMissing,
            SlotSubject::Place(line("b", "x"))
        )
    );
}

#[test]
fn adding_a_present_place_refuses_already_present() {
    let mut store = seeded();
    let candidate = honest(
        &store,
        vec![SlotRequest::Add(line("a", "x"), value("v"))],
        3,
    );
    let outcome = store.admit(&candidate);
    assert_eq!(
        refusal(&outcome),
        (
            SlotFailure::AlreadyPresent,
            SlotSubject::Place(line("a", "x"))
        )
    );
}

#[test]
fn replacing_an_absent_place_refuses_not_found() {
    let mut store = seeded();
    let candidate = honest(
        &store,
        vec![SlotRequest::Replace(line("a", "y"), value("v"))],
        3,
    );
    let outcome = store.admit(&candidate);
    assert_eq!(
        refusal(&outcome),
        (SlotFailure::NotFound, SlotSubject::Place(line("a", "y")))
    );
}

#[test]
fn removing_an_owner_with_children_refuses_not_empty() {
    let mut store = seeded();
    let candidate = honest(&store, vec![SlotRequest::Remove(doc("a"))], 3);
    let outcome = store.admit(&candidate);
    assert_eq!(
        refusal(&outcome),
        (SlotFailure::NotEmpty, SlotSubject::Place(doc("a")))
    );
}

#[test]
fn a_stale_basis_whose_support_changed_refuses_conflict() {
    let mut store = seeded();
    let stale = honest(
        &store,
        vec![SlotRequest::Replace(line("a", "x"), value("one"))],
        3,
    );
    let first = honest(
        &store,
        vec![SlotRequest::Replace(line("a", "x"), value("two"))],
        4,
    );
    assert!(matches!(store.admit(&first), SlotOutcome::Admitted(_)));
    let (failure, subject) = refusal(&store.admit(&stale));
    assert_eq!(failure, SlotFailure::Conflict);
    assert_eq!(
        subject,
        SlotSubject::Support(SupportKey::Slot(line("a", "x")))
    );
}

#[test]
fn a_stale_basis_whose_support_is_unchanged_is_admitted() {
    let mut store = seeded();
    let stale = honest(
        &store,
        vec![SlotRequest::Add(line("a", "y"), value("y"))],
        3,
    );
    let unrelated = honest(&store, vec![SlotRequest::Add(doc("b"), value("doc"))], 4);
    assert!(matches!(store.admit(&unrelated), SlotOutcome::Admitted(_)));
    assert!(matches!(store.admit(&stale), SlotOutcome::Admitted(_)));
}

#[test]
fn a_future_basis_refuses_basis_mismatch() {
    let mut store = seeded();
    let mut candidate = honest(&store, vec![SlotRequest::Get(line("a", "x"))], 3);
    candidate.basis = store.snapshot() + 1;
    assert_eq!(
        refusal(&store.admit(&candidate)),
        (SlotFailure::BasisMismatch, SlotSubject::Operation)
    );
}

#[test]
fn a_claim_that_contradicts_state_refuses_basis_mismatch() {
    let mut store = seeded();
    let mut candidate = honest(&store, vec![SlotRequest::Get(line("a", "x"))], 3);
    for (key, claim) in &mut candidate.claims {
        if *key == SupportKey::Slot(line("a", "x")) {
            *claim = SlotClaim::Absent;
        }
    }
    assert_eq!(
        refusal(&store.admit(&candidate)),
        (
            SlotFailure::BasisMismatch,
            SlotSubject::Support(SupportKey::Slot(line("a", "x")))
        )
    );
}

#[test]
fn insufficient_authority_refuses_unavailable() {
    let mut store = seeded();
    let mut candidate = honest(&store, vec![SlotRequest::Get(line("a", "x"))], 3);
    candidate
        .authority
        .remove(&SlotCollection::owned(doc("a"), b"lines".to_vec()));
    assert_eq!(
        refusal(&store.admit(&candidate)),
        (
            SlotFailure::Unavailable,
            SlotSubject::Support(SupportKey::Slot(line("a", "x")))
        )
    );
}

#[test]
fn a_partial_observation_refuses_incomplete() {
    let mut store = seeded();
    let mut candidate = honest(&store, vec![SlotRequest::Get(line("a", "x"))], 3);
    candidate.claims[0].1 = SlotClaim::Partial;
    let (failure, _) = refusal(&store.admit(&candidate));
    assert_eq!(failure, SlotFailure::Incomplete);
}

#[test]
fn incompleteness_is_refused_before_an_extra_claim() {
    let mut store = seeded();
    let mut candidate = honest(&store, vec![SlotRequest::Get(line("a", "x"))], 3);
    candidate.claims[0].1 = SlotClaim::Partial;
    let extra = SupportKey::Slot(doc("unrequested"));
    let claim = store.observe(&extra);
    candidate.claims.push((extra, claim));
    let (failure, _) = refusal(&store.admit(&candidate));
    assert_eq!(failure, SlotFailure::Incomplete);
}

#[test]
fn a_missing_claim_refuses_incomplete() {
    let mut store = seeded();
    let mut candidate = honest(&store, vec![SlotRequest::Get(line("a", "x"))], 3);
    candidate.claims.pop();
    let (failure, _) = refusal(&store.admit(&candidate));
    assert_eq!(failure, SlotFailure::Incomplete);
}

#[test]
fn a_same_value_replace_is_unchanged_and_keeps_the_snapshot() {
    let mut store = seeded();
    let before = store.snapshot();
    let candidate = honest(
        &store,
        vec![SlotRequest::Replace(line("a", "x"), value("hello"))],
        3,
    );
    let outcome = store.admit(&candidate);
    let admitted = receipt(&outcome);
    assert_eq!(
        admitted.effects,
        vec![(line("a", "x"), SlotEffect::Unchanged)]
    );
    assert_eq!(admitted.snapshot, before);
    assert_eq!(store.snapshot(), before);
}

#[test]
fn two_exclusive_requests_on_one_place_refuse_even_with_equal_values() {
    let mut store = seeded();
    let candidate = honest(
        &store,
        vec![
            SlotRequest::Replace(line("a", "x"), value("v")),
            SlotRequest::Replace(line("a", "x"), value("v")),
        ],
        3,
    );
    assert_eq!(
        refusal(&store.admit(&candidate)),
        (
            SlotFailure::DuplicateMutation,
            SlotSubject::Place(line("a", "x"))
        )
    );
}

/// Two candidates on one basis: `reader` relies on `y` being absent, `writer` inserts it.
fn absence_race(writer_first: bool) -> (SlotOutcome, SlotOutcome) {
    let mut store = seeded();
    let reader = honest(
        &store,
        vec![
            SlotRequest::Get(line("a", "y")),
            SlotRequest::Replace(line("a", "x"), value("saw-absent")),
        ],
        3,
    );
    let writer = honest(
        &store,
        vec![SlotRequest::Add(line("a", "y"), value("inserted"))],
        4,
    );
    if writer_first {
        let w = store.admit(&writer);
        (store.admit(&reader), w)
    } else {
        let r = store.admit(&reader);
        (r, store.admit(&writer))
    }
}

#[test]
fn absence_racing_insertion_cannot_both_commit_writer_first() {
    let (reader, writer) = absence_race(true);
    assert!(matches!(writer, SlotOutcome::Admitted(_)));
    assert_eq!(refusal(&reader).0, SlotFailure::Conflict);
}

/// Reader first is the serial order reader-then-writer: the insertion does not
/// invalidate anything the committed reader relied on, so both commit safely.
#[test]
fn absence_racing_insertion_reader_first_commits_both_in_serial_order() {
    let (reader, writer) = absence_race(false);
    assert!(matches!(reader, SlotOutcome::Admitted(_)));
    assert!(matches!(writer, SlotOutcome::Admitted(_)));
}

/// Two candidates on one basis: one removes owner `b`, the other adds a child under it.
fn owner_race(removal_first: bool) -> (SlotOutcome, SlotOutcome) {
    let mut store = seeded();
    let add_b = honest(&store, vec![SlotRequest::Add(doc("b"), value("doc"))], 3);
    assert!(matches!(store.admit(&add_b), SlotOutcome::Admitted(_)));
    let removal = honest(&store, vec![SlotRequest::Remove(doc("b"))], 4);
    let child = honest(
        &store,
        vec![SlotRequest::Add(line("b", "z"), value("child"))],
        5,
    );
    if removal_first {
        let r = store.admit(&removal);
        (r, store.admit(&child))
    } else {
        let c = store.admit(&child);
        (store.admit(&removal), c)
    }
}

#[test]
fn owner_removal_racing_a_child_add_cannot_both_commit_removal_first() {
    let (removal, child) = owner_race(true);
    assert!(matches!(removal, SlotOutcome::Admitted(_)));
    assert_eq!(refusal(&child).0, SlotFailure::Conflict);
}

#[test]
fn owner_removal_racing_a_child_add_cannot_both_commit_child_first() {
    let (removal, child) = owner_race(false);
    assert!(matches!(child, SlotOutcome::Admitted(_)));
    assert_eq!(refusal(&removal).0, SlotFailure::Conflict);
}

#[test]
fn a_late_domain_failure_applies_nothing() {
    let mut store = seeded();
    let before = store.clone_state();
    let candidate = honest(
        &store,
        vec![
            SlotRequest::Replace(line("a", "x"), value("changed")),
            SlotRequest::Add(line("a", "y"), value("new")),
            SlotRequest::Remove(line("a", "missing")),
        ],
        3,
    );
    assert_eq!(refusal(&store.admit(&candidate)).0, SlotFailure::NotFound);
    assert_eq!(store.clone_state(), before);
}

#[test]
fn a_refusal_record_claims_no_effects_or_observations() {
    let mut store = seeded();
    let candidate = honest(
        &store,
        vec![
            SlotRequest::Get(line("a", "x")),
            SlotRequest::Remove(line("a", "missing")),
        ],
        3,
    );
    store.admit(&candidate);
    let Some(SlotOutcome::Refused(record)) = store.history().last() else {
        panic!("the refusal is in history");
    };
    assert_eq!(record.candidate, [3; 32]);
    assert_eq!(record.failure, SlotFailure::NotFound);
    assert_eq!(record.subject, SlotSubject::Place(line("a", "missing")));
    assert_eq!(record.current_snapshot, store.snapshot());
}

#[test]
fn an_admitted_receipt_lists_only_its_effects_and_new_snapshot() {
    let mut store = seeded();
    let before = store.snapshot();
    let candidate = honest(
        &store,
        vec![SlotRequest::Replace(line("a", "x"), value("bye"))],
        3,
    );
    let outcome = store.admit(&candidate);
    let admitted = receipt(&outcome);
    assert_eq!(
        admitted.effects,
        vec![(line("a", "x"), SlotEffect::Replaced)]
    );
    assert!(admitted.reads.is_empty());
    assert_eq!(admitted.snapshot, before + 1);
    assert_eq!(store.history().last(), Some(&outcome));
}

#[test]
fn failure_codes_match_the_wire_table() {
    let table: Vec<(&str, &str)> = [
        SlotFailure::DuplicateMutation,
        SlotFailure::Unavailable,
        SlotFailure::Incomplete,
        SlotFailure::BasisMismatch,
        SlotFailure::Conflict,
        SlotFailure::OwnerMissing,
        SlotFailure::AlreadyPresent,
        SlotFailure::NotFound,
        SlotFailure::NotEmpty,
        SlotFailure::ModelBound,
    ]
    .iter()
    .map(|failure| (failure.category(), failure.code()))
    .collect();
    assert_eq!(
        table,
        [
            ("domain", "duplicateMutation"),
            ("unavailable", "unavailable"),
            ("resource", "incomplete"),
            ("integrity", "basisMismatch"),
            ("conflict", "conflict"),
            ("domain", "ownerMissing"),
            ("domain", "alreadyPresent"),
            ("domain", "notFound"),
            ("domain", "notEmpty"),
            ("resource", "modelBound"),
        ]
    );
}

#[test]
fn a_change_at_the_last_snapshot_refuses_model_bound_and_applies_nothing() {
    let mut store = seeded();
    store.set_snapshot_for_test(u64::MAX);
    let before = store.clone_state();
    let mut candidate = honest(
        &store,
        vec![SlotRequest::Replace(line("a", "x"), value("v"))],
        3,
    );
    candidate.basis = u64::MAX;
    assert_eq!(
        refusal(&store.admit(&candidate)),
        (SlotFailure::ModelBound, SlotSubject::Operation)
    );
    assert_eq!(store.clone_state(), before);
}

#[path = "tests/membership.rs"]
mod membership;
