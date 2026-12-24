// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! flyingrobots/echo#1859: a request whose application basis is false does
//! not commit, and a log that holds such a commit opens and says so.
//!
//! The writer of today makes no such commit. The log that holds some is
//! `tests/fixtures/false_basis_wal`, which the writer before the change wrote.
//! Its README lists what is in it, and `expected.txt` is what that writer
//! reported of each submission, of its attempts and of its state.

use super::*;
use crate::echo_operation::{
    decode_invocation_route_v1, echo_operation_action_invocation_bytes_v1,
};
use crate::{EchoOperationAnchoredNodeOccupancyV1 as Occupancy, FalseBasisCommit};
use std::fmt::Write as _;

const SEGMENT: &[u8] = include_bytes!(
    "../../../tests/fixtures/false_basis_wal/segments/segment-00000000000000000001.ecwal"
);
const EPOCHS: &[u8] = include_bytes!("../../../tests/fixtures/false_basis_wal/writer-epochs.ecwal");
const EXPECTED: &str = include_str!("../../../tests/fixtures/false_basis_wal/expected.txt");

/// A creation of `node` that says what is at the node already.
fn creation(rig: &Rig, node: NodeKey, says: Occupancy) -> Vec<u8> {
    let claim = crate::echo_operation_anchored_node_creation_application_basis_v1(node, says);
    rig.create(node, claim)
}

/// The two requests of the issue: what they do holds at the parent, and what
/// they say that they read is false.
const FALSE_STATEMENTS: [(NodeKey, Request); 2] = [
    (in_root(DOC), |rig| {
        encoded(&world(rig, doc(), invented(doc())))
    }),
    (in_root(NOWHERE), |rig| {
        creation(rig, in_root(NOWHERE), Occupancy::NodeAndAttachment)
    }),
];

/// The bytes that `node` holds in `host`'s state.
fn content(host: &TrustedRuntimeHost, head: WriterHeadKey, node: NodeKey) -> Option<Vec<u8>> {
    let state = host.runtime().worldlines().get(&head.worldline_id)?.state();
    match state
        .store(&node.warp_id)?
        .node_attachment(&node.local_id)?
    {
        crate::AttachmentValue::Atom(atom) => Some(atom.bytes.to_vec()),
        crate::AttachmentValue::Descend(_) => None,
    }
}

/// Installs the policy that a reopened host needs to decide an Action.
fn admit_actions(host: &mut TrustedRuntimeHost, head: WriterHeadKey) {
    let open = EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX);
    host.install_echo_operation_action_admission_policy_v1(
        crate::EchoOperationInvocationAdmissionPolicy::new(
            read_authority(),
            read_grant(head).identity(),
            open,
        ),
    );
}

// ---------------------------------------------------------------------------
// The writer
// ---------------------------------------------------------------------------

/// The request is refused, its node keeps what it held, and the log opens
/// with the same outcome.
#[test]
fn a_request_with_a_false_statement_is_refused_and_the_log_opens() {
    for (node, subject) in FALSE_STATEMENTS {
        for unit in UNITS {
            let dir = wal_dir();
            let mut rig = Rig::new(dir.path(), mixed_state());
            let before = content(&rig.host, rig.head, node);
            let bytes = subject(&rig);
            let ids = decide(&mut rig, unit, bytes);
            assert_eq!(
                obstruction(&rig.outcome(&ids[0])).kind(),
                Kind::PreconditionMismatch,
                "{node:?} {unit:?}"
            );
            assert_eq!(content(&rig.host, rig.head, node), before);
            let live = report(&rig.host, rig.head, &ids);
            drop(rig);
            reopened_as(dir.path(), mixed_state(), &live, &ids).expect("the log opens");
        }
    }
}

/// A refused request keeps no other one from committing: the honest write
/// commits, also when the false one is decided first.
#[test]
fn a_false_statement_wins_no_conflict() {
    let dir = wal_dir();
    let mut rig = Rig::new(dir.path(), mixed_state());
    let head = rig.head;
    let honest = rig.honest_write();
    let first = (0_u8..=255)
        .map(|byte| encoded(&rig.write(doc(), invented(doc()), b"hello", &[b'w', byte])))
        .find(|bytes| ingress(head, bytes) < ingress(head, &honest))
        .expect("some replacement sorts first");
    let ids = [first, honest].map(|bytes| durable(&mut rig.host, head, bytes));
    rig.host.tick_once().expect("the Tick runs");
    assert_eq!(
        obstruction(&rig.outcome(&ids[0])).kind(),
        Kind::PreconditionMismatch
    );
    assert!(matches!(
        rig.outcome(&ids[1]),
        EchoOperationActionOutcomeV1::Committed(_)
    ));
    let live = report(&rig.host, head, &ids);
    drop(rig);
    reopened_as(dir.path(), mixed_state(), &live, &ids).expect("the log opens");
}

/// In a unit that aborts, the refusal is held pending and decided again.
#[test]
fn a_false_statement_beside_a_violation_reopens() {
    let dir = wal_dir();
    let mut rig = Rig::new(dir.path(), mixed_state());
    let head = rig.head;
    let violator = rig.companion();
    inject_fixed_invariant_for_test(invocation_id(&violator));
    let subject = encoded(&world(&rig, doc(), invented(doc())));
    let read = read_expecting(&rig.host, head, b"hello");
    let ids = [violator, subject, read].map(|bytes| durable(&mut rig.host, head, bytes));
    rig.host.tick_once().expect("the Tick runs");
    assert_eq!(rig.host.next_action_attempt_sequence, 1, "the unit aborts");
    let undecided =
        |host: &TrustedRuntimeHost| host.echo_operation_action_outcome_v1(&ids[1]).is_none();
    assert!(undecided(&rig.host), "the refusal is pending");
    let live = report(&rig.host, head, &ids);
    drop(rig);
    let (mut fresh, _) = reopen(dir.path(), mixed_state()).expect("the log opens");
    assert_eq!(report(&fresh, head, &ids), live);
    admit_actions(&mut fresh, head);
    fresh.tick_once().expect("the Tick runs");
    let outcome = fresh
        .echo_operation_action_outcome_v1(&ids[1])
        .cloned()
        .expect("the request is decided");
    assert_eq!(obstruction(&outcome).kind(), Kind::PreconditionMismatch);
    let live = report(&fresh, head, &ids);
    drop(fresh);
    reopened_as(dir.path(), mixed_state(), &live, &ids).expect("the log opens again");
}

// ---------------------------------------------------------------------------
// The log of the writer before
// ---------------------------------------------------------------------------

/// A copy of the fixture, since an opening writes to a log.
fn the_log_of_the_writer_before() -> super::super::super::wal_recovery::WalDir {
    let dir = wal_dir();
    let segments = dir.path().join("segments");
    std::fs::create_dir(&segments).expect("the segments directory");
    std::fs::write(segments.join("segment-00000000000000000001.ecwal"), SEGMENT)
        .expect("the segment is copied");
    std::fs::write(dir.path().join("writer-epochs.ecwal"), EPOCHS).expect("the epochs are copied");
    dir
}

/// The submission that `expected.txt` calls `name`.
fn submission(name: &str) -> Hash {
    let line = EXPECTED
        .lines()
        .find(|line| line.split(' ').next() == Some(name))
        .expect("the fixture has the submission");
    let id = line.split(' ').nth(1).expect("a submission");
    hex::decode(id)
        .expect("hexadecimal")
        .try_into()
        .expect("32 bytes")
}

/// What `host` says of the submissions of `expected.txt`, as that file has it.
fn as_expected(host: &TrustedRuntimeHost, head: WriterHeadKey) -> String {
    let mut text = String::new();
    for name in EXPECTED
        .lines()
        .filter_map(|line| line.split(' ').next())
        .filter(|name| !["state", "attempts"].contains(name))
    {
        let id = submission(name);
        let (word, at) = match host.echo_operation_action_outcome_v1(&id) {
            Some(EchoOperationActionOutcomeV1::Committed(receipt)) => {
                ("committed", receipt.decision_coordinate())
            }
            Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(conflict)) => {
                ("conflict", conflict.decision_coordinate())
            }
            Some(EchoOperationActionOutcomeV1::Violated(_)) => ("violated", None),
            other => panic!("{name}: {other:?}"),
        };
        let at = at.map_or_else(
            || "- -".to_owned(),
            |at| {
                format!(
                    "{} {}",
                    hex::encode(at.commit_id()),
                    hex::encode(at.tick_receipt_digest())
                )
            },
        );
        writeln!(text, "{name} {} {word} {at}", hex::encode(id)).expect("it is written");
    }
    let parent = host
        .echo_operation_evaluation_basis_v1(head, holds(doc()))
        .expect("the parent's basis");
    writeln!(
        text,
        "state {} {} {}\nattempts {}",
        parent.worldline_tick().as_u64(),
        hex::encode(parent.commit_id()),
        hex::encode(parent.state_root()),
        host.next_action_attempt_sequence
    )
    .expect("it is written");
    text
}

/// The log opens with every outcome, every attempt and the state that the
/// writer before had, the honest work after the false commits included.
#[test]
fn a_log_of_the_writer_before_opens_as_it_was_written() {
    let dir = the_log_of_the_writer_before();
    let (host, head) = reopen(dir.path(), mixed_state()).expect("the log opens");
    assert_eq!(as_expected(&host, head), EXPECTED);
    assert_eq!(content(&host, head, doc()), Some(b"five".to_vec()));
    assert_eq!(
        content(&host, head, in_root(NOWHERE)),
        Some(b"created".to_vec())
    );
}

/// The host names each commit on a false statement, with the operation, what
/// was stated and what the parent held. It does so at every opening, also
/// after more work, and names nothing else: not the honest commits, and not
/// the request that lost its conflict.
#[test]
fn every_opening_reports_the_commits_on_a_false_basis() {
    let created = in_root(NOWHERE);
    let occupied =
        |says| crate::echo_operation_anchored_node_creation_application_basis_v1(created, says);
    // The name of the commit, its node, and the two statements about it.
    let expected = [
        ("false-write", doc(), invented(doc()), holds(doc())),
        (
            "false-creation",
            created,
            occupied(Occupancy::NodeAndAttachment),
            occupied(Occupancy::Absent),
        ),
        (
            "false-winner",
            doc(),
            invented(doc()),
            claims(doc(), b"three"),
        ),
        (
            "false-pending",
            doc(),
            invented(doc()),
            claims(doc(), b"four"),
        ),
    ];
    let other = wal_dir();
    let mut rig = Rig::new(other.path(), mixed_state());
    let dir = the_log_of_the_writer_before();
    for opening in 0_u32..3 {
        let (host, head) = reopen(dir.path(), mixed_state()).expect("the log opens");
        let reported = host.commits_on_false_basis();
        assert_eq!(reported.len(), expected.len(), "{reported:?}");
        for (commit, (name, node, stated, held)) in reported.iter().zip(expected) {
            let id = submission(name);
            let Some(EchoOperationActionOutcomeV1::Committed(receipt)) =
                host.echo_operation_action_outcome_v1(&id)
            else {
                panic!("{name} committed");
            };
            let installed = if node == created {
                &rig.create
            } else {
                &rig.write
            };
            assert_eq!(
                *commit,
                FalseBasisCommit {
                    submission_id: id,
                    decided_at: receipt.decision_coordinate().expect("a decision"),
                    package_id: installed.package_id(),
                    operation_coordinate: installed.operation_coordinate().to_owned(),
                    node,
                    stated_application_basis: stated,
                    held_application_basis: held,
                },
                "{name}"
            );
        }
        // The host that opened the log goes on with it.
        rig = Rig { host, head, ..rig };
        admit_actions(&mut rig.host, head);
        let bytes = rig.create_fresh(in_root(numbered(COMPANION, 100 + opening)));
        rig.commit(bytes);
        assert_eq!(rig.host.commits_on_false_basis().len(), expected.len());
        drop(std::mem::replace(
            &mut rig.host,
            try_bare_host_on(None, mixed_state()).expect("a host").0,
        ));
    }
}

/// A log without such a commit reports none, whatever else is in it.
#[test]
fn a_log_without_a_commit_on_a_false_basis_reports_none() {
    let dir = wal_dir();
    let mut rig = Rig::new(dir.path(), mixed_state());
    let refused = encoded(&world(&rig, doc(), invented(doc())));
    decide(&mut rig, Unit::BesideACommit, refused);
    let honest = rig.honest_write();
    rig.commit(honest);
    assert!(rig.host.commits_on_false_basis().is_empty());
    drop(rig);
    let (fresh, _) = reopen(dir.path(), mixed_state()).expect("the log opens");
    assert!(fresh.commits_on_false_basis().is_empty());
}

/// The exception is for the application basis alone. The same commits with a
/// request that is false in one more coordinate are refused, and so are they
/// with another false statement than the one they committed on.
#[test]
fn a_commit_on_a_false_basis_is_checked_in_every_other_coordinate() {
    let dir = the_log_of_the_writer_before();
    let (host, head) = reopen(dir.path(), mixed_state()).expect("the log opens");
    let recovery = host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("the records are whole");
    parent_states(&host, &recovery).expect("the untouched records are accepted");
    for name in ["false-write", "false-creation", "false-winner"] {
        let id = submission(name);
        let retained = recovery
            .witnessed_submissions
            .records()
            .iter()
            .find(|record| record.submission.submission_id == id)
            .and_then(|record| echo_operation_action_invocation_bytes_v1(&record.envelope))
            .expect("the retained request")
            .to_vec();
        let (_, basis) = decode_invocation_route_v1(&retained).expect("the request decodes");
        for (coordinate, forged) in forged_bases(basis) {
            let forged = resubmitted(head, &recovery, id, &rebased(&retained, forged));
            refused_for(
                parent_states(&host, &forged),
                "Action basis",
                (name, coordinate),
            );
        }
        let mut value = decode_canonical_cbor_v1(&retained).expect("canonical");
        let fields = field(&mut value, "evaluation_basis");
        *field(fields, "application_basis_value_identity") = Value::Bytes(vec![0x5d; 32]);
        let other = encode_canonical_cbor_v1(&value).expect("the request encodes");
        refused_for(
            parent_states(&host, &resubmitted(head, &recovery, id, &other)),
            "cannot be reconstructed",
            (name, "another false statement"),
        );
    }
}
