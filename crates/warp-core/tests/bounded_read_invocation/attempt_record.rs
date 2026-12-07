// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The non-commit record of ruling C016 through the public tick: a bounded
//! read's terminal result that does not commit is recorded as one attempt
//! transaction, published with an Attempt coordinate, and recovered from
//! the WAL (flyingrobots/echo#1065).
//!
//! The rejection vectors change one recorded field of a real attempt record
//! and show recovery refuses it: each violates one condition alone (C016
//! "Required outcomes").

use super::tick::{document, read_root_invocation};
use super::*;

/// `read_root_invocation` with its input's `typeId` replaced by `type_id`.
fn reading_type(owner: &TrustedRuntimeHost, head_key: WriterHeadKey, type_id: [u8; 32]) -> Vec<u8> {
    let mut value = decode_canonical_cbor_v1(&read_root_invocation(owner, head_key)).unwrap();
    let Value::Bytes(input) = field_mut(&mut value, "application_input_bytes").clone() else {
        panic!("the input is bytes");
    };
    let mut input = decode_canonical_cbor_v1(&input).unwrap();
    let Value::Map(address) = field_mut(&mut input, "address") else {
        panic!("the address is a map");
    };
    for (key, field) in address.iter_mut() {
        if *key == text("typeId") {
            *field = Value::Bytes(type_id.to_vec());
        }
    }
    set(
        &mut value,
        "application_input_bytes",
        Value::Bytes(encode_canonical_cbor_v1(&input).unwrap()),
    );
    encode_canonical_cbor_v1(&value).unwrap()
}

/// `read_root_invocation` whose aperture names another node of the root's
/// warp, so the read stops before it is taken.
fn outside_aperture(owner: &TrustedRuntimeHost, head_key: WriterHeadKey) -> Vec<u8> {
    let mut value = decode_canonical_cbor_v1(&read_root_invocation(owner, head_key)).unwrap();
    let root = fixture_root();
    set(
        &mut value,
        "read_aperture",
        Value::Array(vec![aperture_entry(root.warp_id.0, [0x0d; 32])]),
    );
    encode_canonical_cbor_v1(&value).unwrap()
}

fn submit(
    owner: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    invocation: impl FnOnce(&TrustedRuntimeHost) -> Vec<u8>,
) -> [u8; 32] {
    let invocation = invocation(owner);
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head_key }, invocation)
            .expect("public invocation decoding accepts the read");
    owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the read is durably submitted")
        .submission_id
}

fn hello_host() -> (TrustedRuntimeHost, WriterHeadKey) {
    runtime_host_seeded(
        OPEN_HOST,
        Wal::InMemory,
        Some(warp_core::AttachmentValue::Atom(
            warp_core::AtomPayload::new(document(), bytes::Bytes::from_static(b"hello")),
        )),
    )
}

fn schema() -> [u8; 32] {
    profile_digest("echo.operation.basis.compiler-produced-bounded-read/v1")
}

/// Ticks once and returns the outcome of `submission_id`, checking that the
/// pass made no commit: no step, and the parent and frontier unchanged.
fn tick_without_commit(
    owner: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    submission_id: &[u8; 32],
) -> warp_core::EchoOperationBoundedReadResultV1 {
    let node = fixture_root().local_id.0;
    let application_basis = EchoOperationApplicationBasisV1::new(schema(), node);
    let before = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .unwrap();
    let steps = owner.tick_once().expect("the pass runs");
    assert!(steps.is_empty(), "no commit");
    let after = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis)
        .unwrap();
    assert_eq!(after, before, "the parent and frontier are unchanged");
    let Some(warp_core::EchoOperationActionOutcomeV1::BoundedRead(result)) =
        owner.echo_operation_action_outcome_v1(submission_id)
    else {
        panic!(
            "a bounded-read arm: {:?}",
            owner.echo_operation_action_outcome_v1(submission_id)
        );
    };
    let Some(warp_core::EchoOperationActionCoordinateV1::Attempt(coordinate)) = result.coordinate()
    else {
        panic!("an Attempt coordinate: {result:?}");
    };
    assert_eq!(coordinate.parent_commit_id(), before.commit_id());
    assert_eq!(coordinate.parent_frontier_tick(), before.worldline_tick());
    (**result).clone()
}

/// A wrong-type read: `Failed` (tag 6) with no commit, recorded as one
/// attempt; a second failure takes the next attempt sequence.
#[test]
fn wrong_type_is_recorded_as_an_attempt() {
    let (mut owner, head_key) = hello_host();
    let first = submit(&mut owner, head_key, |owner| {
        reading_type(owner, head_key, make_type_id("not-document").0)
    });
    let result = tick_without_commit(&mut owner, head_key, &first);
    assert!(matches!(
        result.arm(),
        warp_core::EchoOperationBoundedReadArmV1::Failed { coverage, .. } if coverage.is_empty()
    ));
    let Some(warp_core::EchoBoundedReadObservationLookupV1::Retained(observation)) =
        owner.echo_operation_bounded_read_observation_v1(&first)
    else {
        panic!("the failed read's observation is published");
    };
    assert_eq!(observation.charge(), 5);
    let second = submit(&mut owner, head_key, |owner| {
        reading_type(owner, head_key, make_type_id("also-not-document").0)
    });
    let next = tick_without_commit(&mut owner, head_key, &second);
    let sequence = |result: &warp_core::EchoOperationBoundedReadResultV1| match result.coordinate()
    {
        Some(warp_core::EchoOperationActionCoordinateV1::Attempt(coordinate)) => {
            coordinate.attempt_sequence()
        }
        _ => unreachable!(),
    };
    assert_eq!(sequence(&next), sequence(&result) + 1);
    let recovered = owner
        .runtime_wal()
        .expect("the in-memory WAL is open")
        .recover_read_only()
        .expect("the WAL recovers");
    assert_eq!(recovered.action_attempt_count_for_test(), 2);
    recovered
        .validate_action_attempts_for_test(&owner)
        .expect("the recorded attempts validate");
}

/// An aperture miss: `ReadOutsideAperture` (tag 8), with no commit.
#[test]
fn aperture_miss_is_recorded_as_an_attempt() {
    let (mut owner, head_key) = hello_host();
    let read = submit(&mut owner, head_key, |owner| {
        outside_aperture(owner, head_key)
    });
    let result = tick_without_commit(&mut owner, head_key, &read);
    let warp_core::EchoOperationBoundedReadArmV1::ReadOutsideAperture { address, .. } =
        result.arm()
    else {
        panic!("tag 8: {result:?}");
    };
    assert_eq!(*address, fixture_root());
    assert!(owner
        .echo_operation_bounded_read_observation_v1(&read)
        .is_none());
    owner
        .runtime_wal()
        .unwrap()
        .recover_read_only()
        .unwrap()
        .validate_action_attempts_for_test(&owner)
        .expect("the recorded attempt validates");
}

/// A read decided after a commit moved its parent: `RefusedStale` (tag 5),
/// with no commit.
#[test]
fn stale_read_is_recorded_as_an_attempt() {
    let (mut owner, head_key) = hello_host();
    // A distinct invocation on the basis before the first read commits; the
    // stale check precedes evaluation, so what it reads is never evaluated.
    let stale_invocation = reading_type(&owner, head_key, make_type_id("not-document").0);
    let first = submit(&mut owner, head_key, |owner| {
        read_root_invocation(owner, head_key)
    });
    assert_eq!(owner.tick_once().expect("the pass runs").len(), 1);
    assert!(matches!(
        owner.echo_operation_action_outcome_v1(&first),
        Some(warp_core::EchoOperationActionOutcomeV1::Committed(_))
    ));
    let stale = submit(&mut owner, head_key, |_| stale_invocation);
    if let Some(refusal) = owner.echo_operation_action_admission_obstruction_v1(&stale) {
        panic!("admission refused the stale read: {refusal:?}");
    }
    let result = tick_without_commit(&mut owner, head_key, &stale);
    assert!(
        matches!(
            result.arm(),
            warp_core::EchoOperationBoundedReadArmV1::RefusedStale { .. }
        ),
        "{result:?}"
    );
    owner
        .runtime_wal()
        .unwrap()
        .recover_read_only()
        .unwrap()
        .validate_action_attempts_for_test(&owner)
        .expect("the recorded attempt validates");
}

/// Recovers `owner`'s WAL, applies `tamper` to attempt `index`, and shows
/// that recovery refuses it for the condition `expected` names.
fn refused(
    owner: &TrustedRuntimeHost,
    index: usize,
    tamper: warp_core::ActionAttemptTamperForTest,
    expected: &str,
) {
    let mut recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    recovered
        .validate_action_attempts_for_test(owner)
        .expect("the untampered record validates");
    recovered.tamper_action_attempt_for_test(index, tamper);
    let error = recovered
        .validate_action_attempts_for_test(owner)
        .expect_err("the tampered record is refused");
    assert!(
        error.to_string().contains(expected),
        "{tamper:?} is refused for {expected:?}, got {error}"
    );
}

/// Rejection vectors for a `Failed` attempt: a changed invocation identity,
/// a changed re-derived observation, a wrong parent commit, a wrong parent
/// frontier tick, a zero grant digest on a bounded read, a ticket that is
/// not its admission's.
#[test]
fn failed_attempt_rejection_vectors() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (mut owner, head_key) = hello_host();
    let read = submit(&mut owner, head_key, |owner| {
        reading_type(owner, head_key, make_type_id("not-document").0)
    });
    tick_without_commit(&mut owner, head_key, &read);
    for (tamper, expected) in [
        (Tamper::InvocationId, "not bound to its invocation"),
        (Tamper::Observation, "differs from its re-derivation"),
        (
            Tamper::ParentCommit,
            "parent is not the frontier at its position",
        ),
        (
            Tamper::ParentFrontierTick,
            "parent state cannot be reconstructed",
        ),
        (Tamper::GrantDigestZero, "grant does not resolve"),
        (Tamper::TicketDigest, "ticket is not its admission's"),
    ] {
        refused(&owner, 0, tamper, expected);
    }
}

/// N1 rules 5 and 6 across two records: a reused sequence and a regressed
/// pass global tick are refused.
#[test]
fn sequence_and_pass_tick_rejection_vectors() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (mut owner, head_key) = hello_host();
    for type_label in ["not-document", "also-not-document"] {
        let read = submit(&mut owner, head_key, |owner| {
            reading_type(owner, head_key, make_type_id(type_label).0)
        });
        tick_without_commit(&mut owner, head_key, &read);
    }
    let recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    recovered.validate_action_attempts_for_test(&owner).unwrap();
    refused(
        &owner,
        1,
        Tamper::Sequence(0),
        "sequences strictly increase",
    );
    refused(
        &owner,
        1,
        Tamper::PassGlobalTick(0),
        "pass global tick decreases",
    );
}

/// Rejection vectors for an aperture stop: V7 (a changed input digest), V5
/// (an address inside the aperture) and V6 (an address outside the
/// aperture that is not the plan's read).
#[test]
fn aperture_stop_rejection_vectors() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (mut owner, head_key) = hello_host();
    let read = submit(&mut owner, head_key, |owner| {
        outside_aperture(owner, head_key)
    });
    tick_without_commit(&mut owner, head_key, &read);
    for (tamper, expected) in [
        (Tamper::InputDigest, "V7"),
        (Tamper::AddressInsideAperture([0x0d; 32]), "V5"),
        (Tamper::AddressUnrelatedToRead([0x0e; 32]), "V6"),
        (Tamper::InvocationId, "not bound to its invocation"),
    ] {
        refused(&owner, 0, tamper, expected);
    }
}

fn second_head(first: WriterHeadKey) -> WriterHeadKey {
    WriterHeadKey {
        worldline_id: first.worldline_id,
        head_id: make_head_id("bounded-read-second-writer"),
    }
}

/// `hello_host` with a second writer head on the same worldline.
fn two_head_host() -> (TrustedRuntimeHost, WriterHeadKey, WriterHeadKey) {
    let (owner, first) = hello_host();
    let second = second_head(first);
    let mut parts = owner.into_parts();
    parts
        .runtime_mut()
        .register_writer_head(WriterHead::with_routing(
            second,
            PlaybackMode::Play,
            InboxPolicy::AcceptAll,
            None,
            false,
        ))
        .expect("the second writer registers");
    (TrustedRuntimeHost::from_parts(parts), first, second)
}

/// C016 N1 rule 9: one pass with a failing read on one head and a
/// committing read on another head of the same worldline writes its units
/// in scheduler order, so each attempt names the parent current at its log
/// position. Both assignments of the two reads to the two heads validate.
#[test]
fn a_pass_writes_its_units_in_scheduler_order() {
    for failing_first in [true, false] {
        let (mut owner, first, second) = two_head_host();
        let (failing, committing) = if failing_first {
            (first, second)
        } else {
            (second, first)
        };
        let failed = submit(&mut owner, failing, |owner| {
            reading_type(owner, failing, make_type_id("not-document").0)
        });
        let committed = submit(&mut owner, committing, |owner| {
            read_root_invocation(owner, committing)
        });
        owner.tick_once().expect("the pass runs");
        assert!(matches!(
            owner.echo_operation_action_outcome_v1(&committed),
            Some(warp_core::EchoOperationActionOutcomeV1::Committed(_))
        ));
        assert!(matches!(
            owner.echo_operation_action_outcome_v1(&failed),
            Some(warp_core::EchoOperationActionOutcomeV1::BoundedRead(_))
        ));
        owner
            .runtime_wal()
            .unwrap()
            .recover_read_only()
            .unwrap()
            .validate_action_attempts_for_test(&owner)
            .unwrap_or_else(|error| {
                panic!("failing_first = {failing_first}: the pass's records validate: {error}")
            });
    }
}

/// C016 N1 rule 7 and N4 rule 2, custody: an acceptance after its attempt,
/// an attempt on another head than the accepted one, a changed contract and
/// a second terminal record for one submission are each refused.
#[test]
fn custody_rejection_vectors() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (mut owner, first, second) = two_head_host();
    let read = submit(&mut owner, first, |owner| {
        reading_type(owner, first, make_type_id("not-document").0)
    });
    tick_without_commit(&mut owner, first, &read);
    for (tamper, expected) in [
        (
            Tamper::AcceptanceAfterAttempt,
            "acceptance does not precede its attempt",
        ),
        (
            Tamper::WriterHead(*second.head_id.as_bytes()),
            "accepted for another head",
        ),
        (Tamper::Contract, "contract is not its ticket's"),
        (Tamper::DuplicateTerminal, "terminal more than once"),
    ] {
        refused(&owner, 0, tamper, expected);
    }
}

/// Attempt replay streams each re-derived observation into the bounded
/// recovery store as it validates the record, so it never holds the
/// observations of many failed reads at once. Measured as the recovery
/// store's peak retained observation bytes during one replay under a
/// ceiling of zero (before the change the replay instead collected every
/// observation in a list: 8 for these 8 reads).
#[test]
fn attempt_replay_holds_no_observations_outside_the_store() {
    let (mut owner, head_key) = hello_host();
    for ordinal in 0..8_u8 {
        let read = submit(&mut owner, head_key, |owner| {
            reading_type(
                owner,
                head_key,
                make_type_id(&format!("not-document-{ordinal}")).0,
            )
        });
        tick_without_commit(&mut owner, head_key, &read);
    }
    owner.set_echo_operation_bounded_read_observation_cache_ceiling_v1(0);
    let recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    assert_eq!(
        recovered
            .action_attempt_observation_peak_for_test(&owner)
            .expect("the attempts validate"),
        0
    );
}

/// C016 "Required outcomes" (a wrong parent, not only at genesis): after a
/// commit, a failed read's attempt names that commit as its parent; a record
/// naming any other parent is refused.
#[test]
fn a_wrong_parent_after_a_commit_is_refused() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (mut owner, head_key) = hello_host();
    let first = submit(&mut owner, head_key, |owner| {
        read_root_invocation(owner, head_key)
    });
    assert_eq!(owner.tick_once().expect("the pass runs").len(), 1);
    assert!(matches!(
        owner.echo_operation_action_outcome_v1(&first),
        Some(warp_core::EchoOperationActionOutcomeV1::Committed(_))
    ));
    let read = submit(&mut owner, head_key, |owner| {
        reading_type(owner, head_key, make_type_id("not-document").0)
    });
    tick_without_commit(&mut owner, head_key, &read);
    refused(
        &owner,
        0,
        Tamper::ParentCommit,
        "parent is not the frontier at its position",
    );
}

/// C016 "Required outcomes", an invocation-H32 vector for tag 5: a stale
/// refusal whose record changes only its invocation identity is refused.
#[test]
fn a_stale_refusal_with_another_invocation_is_refused() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (mut owner, head_key) = hello_host();
    let stale_invocation = reading_type(&owner, head_key, make_type_id("not-document").0);
    submit(&mut owner, head_key, |owner| {
        read_root_invocation(owner, head_key)
    });
    assert_eq!(owner.tick_once().expect("the pass runs").len(), 1);
    let stale = submit(&mut owner, head_key, |_| stale_invocation);
    let result = tick_without_commit(&mut owner, head_key, &stale);
    assert!(
        matches!(
            result.arm(),
            warp_core::EchoOperationBoundedReadArmV1::RefusedStale { .. }
        ),
        "the stale read is RefusedStale (tag 5), not Failed: {result:?}"
    );
    refused(
        &owner,
        0,
        Tamper::InvocationId,
        "not bound to its invocation",
    );
}

/// The reader-predicate gate's overlap at the host (flyingrobots/echo#1372;
/// C016 N4 rule 6): the aperture stop's rejection vectors V5, V6 and V7 are
/// each refused for their own predicate, and with that check removed the
/// record is still refused: by the unit replay of flyingrobots/echo#1289,
/// or for V5 by V6. Each
/// predicate is proved alone at `validate_bounded_read_arm`
/// (`aperture_stop_predicates_are_proved_by_mutations` in the crate).
#[test]
fn aperture_stop_predicates_overlap_the_unit_replay() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    use warp_core::{disable_reader_predicate_for_test, ReaderPredicateV1 as Pred};
    let (mut owner, head_key) = hello_host();
    let read = submit(&mut owner, head_key, |owner| {
        outside_aperture(owner, head_key)
    });
    tick_without_commit(&mut owner, head_key, &read);
    let replay = "differs from the writer's replay";
    for (tamper, predicate, overlap) in [
        (Tamper::InputDigest, Pred::V7, replay),
        // An address inside the aperture is never where the plan's read
        // stops, so V6 refuses it too.
        (Tamper::AddressInsideAperture([0x0d; 32]), Pred::V5, "V6:"),
        (Tamper::AddressUnrelatedToRead([0x0e; 32]), Pred::V6, replay),
    ] {
        refused(&owner, 0, tamper, predicate.label());
        let _off = disable_reader_predicate_for_test(predicate);
        refused(&owner, 0, tamper, overlap);
    }
}
