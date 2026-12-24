// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! What the report of a log's unfinished pieces names when the write of a
//! decision has no commit (flyingrobots/echo#1837): a Tick, an attempt and an
//! admission refusal. Each names the submission whose decision was lost. And
//! which committed refusals the report marks.

use super::bounded_read_attempt_faults::{host as read_host, submit_violator};
use super::bounded_read_observation::{install_admission_only, refusable_read, reopen};
use super::{
    action_invocation, digest, fixture_host, install_fixture_operation, invocation_policy,
};
use super::{TempWalDir, TrustedRuntimeHost};
use warp_core::causal_wal::{
    FilesystemWalFaultPlan, FilesystemWalFaultTarget, WalPieceContents, WalRecordKind,
    WalTransactionKind,
};
use warp_core::{
    EchoOperationBudgetV1, EchoOperationInvocationAdmissionPolicy, IngressTarget,
    InstalledEchoOperation, LateGrantRefusal, NodeKey, StorageObservation, TrustedRuntimeWalConfig,
    UnfinishedWork, WriterHeadKey,
};

/// The one piece of the pass whose commit after `skipped` others fails.
fn piece_of_failed_pass(owner: &mut TrustedRuntimeHost, skipped: u32) -> WalPieceContents {
    owner
        .inject_runtime_wal_filesystem_fault_for_test(
            FilesystemWalFaultPlan::fail_next(FilesystemWalFaultTarget::FlushCommit).after(skipped),
        )
        .expect("the fault plan installs");
    assert!(owner.tick_once().is_err(), "the commit is not written");
    let StorageObservation::Present(mut work) = unfinished(owner) else {
        panic!("a piece was set aside");
    };
    assert_eq!(work.pieces.len(), 1, "{work:?}");
    match work.pieces.remove(0).contents {
        StorageObservation::Present(contents) => contents,
        other => panic!("the piece is readable: {other:?}"),
    }
}

fn unfinished(owner: &TrustedRuntimeHost) -> StorageObservation<UnfinishedWork> {
    owner
        .runtime_wal()
        .expect("the log is open")
        .unfinished_work()
}

/// The late refusals that `owner` reports. There are no pieces beside them.
fn late_refusals(owner: &TrustedRuntimeHost) -> Vec<LateGrantRefusal> {
    match unfinished(owner) {
        StorageObservation::Present(work) => {
            assert_eq!(work.pieces, []);
            work.late_grant_refusals
        }
        StorageObservation::Absent => Vec::new(),
        StorageObservation::Indeterminate(error) => panic!("no report: {error}"),
    }
}

/// A host on the log at `wal_dir`, whose policy takes only `grant`.
fn host_with_grant(
    wal_dir: &TempWalDir,
    grant: u8,
) -> (TrustedRuntimeHost, WriterHeadKey, NodeKey) {
    let (mut owner, head_key, node) = fixture_host();
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the filesystem WAL opens");
    owner.install_echo_operation_action_admission_policy_v1(
        EchoOperationInvocationAdmissionPolicy::new(
            digest("fixture-authority-profile"),
            [grant; 32],
            EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
        ),
    );
    (owner, head_key, node)
}

fn submit_replacement(
    owner: &mut TrustedRuntimeHost,
    installed: &InstalledEchoOperation,
    head_key: WriterHeadKey,
    node: NodeKey,
    replacement: &[u8],
) -> [u8; 32] {
    let invocation = action_invocation(owner, installed, head_key, node, b"before", replacement);
    let envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        invocation,
    )
    .expect("the invocation becomes one Action");
    owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the acceptance commits")
        .submission_id
}

/// A refusal for its grant can have replaced another outcome only if a later
/// opening made it. The report marks that one, at every opening after it, and
/// not one that the accepting opening made.
#[test]
fn a_refusal_for_its_grant_by_a_later_opening_is_marked() {
    let wal_dir = TempWalDir::new();
    let (mut owner, head_key, node) = host_with_grant(&wal_dir, 0x7e);
    let installed = install_fixture_operation(&mut owner);
    let refused_at_once = submit_replacement(&mut owner, &installed, head_key, node, b"first");
    owner.tick_once().expect("the pass runs");
    assert!(owner.echo_operation_action_admission_refusal_is_terminal_v1(&refused_at_once));
    assert_eq!(late_refusals(&owner), []);
    let left_waiting = submit_replacement(&mut owner, &installed, head_key, node, b"second");
    drop(owner);

    let (mut owner, _, _) = host_with_grant(&wal_dir, 0x7e);
    assert_eq!(late_refusals(&owner), []);
    owner.tick_once().expect("the pass runs");
    assert!(owner.echo_operation_action_admission_refusal_is_terminal_v1(&left_waiting));
    let marked = late_refusals(&owner);
    assert_eq!(marked.len(), 1, "{marked:?}");
    assert_eq!(marked[0].submission_id, left_waiting);
    assert_ne!(marked[0].accepted_in, marked[0].refused_in);
    drop(owner);

    let (owner, _, _) = host_with_grant(&wal_dir, 0x7f);
    assert_eq!(late_refusals(&owner), marked);
}

/// A refusal for another reason is not marked, whichever opening made it.
#[test]
fn a_later_refusal_for_another_reason_is_not_marked() {
    let wal_dir = TempWalDir::new();
    let (owner, submission) = refusable_read(wal_dir.path());
    drop(owner);
    let (mut owner, _) = reopen(wal_dir.path());
    install_admission_only(&mut owner);
    owner.tick_once().expect("the pass runs");
    assert!(owner.echo_operation_action_admission_refusal_is_terminal_v1(&submission));
    assert_eq!(late_refusals(&owner), []);
}

#[test]
fn a_tick_without_a_commit_names_its_submission() {
    let wal_dir = TempWalDir::new();
    let (mut owner, head_key, node) = fixture_host();
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the filesystem WAL opens");
    let installed = install_fixture_operation(&mut owner);
    owner.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let invocation = action_invocation(&owner, &installed, head_key, node, b"before", b"after");
    let envelope = warp_core::echo_operation_action_envelope_v1(
        IngressTarget::ExactHead { key: head_key },
        invocation,
    )
    .expect("the invocation becomes one Action");
    let submission = owner
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("the acceptance commits")
        .submission_id;
    let piece = piece_of_failed_pass(&mut owner, 0);
    assert_eq!(
        piece.record_kinds,
        [
            WalRecordKind::TickReceiptRecorded,
            WalRecordKind::ReceiptCorrelationRecorded,
            WalRecordKind::ExecutableOperationActionOutcomeRecorded,
            WalRecordKind::RuntimeStateDeltaRecorded,
        ]
    );
    assert_eq!(
        piece.transaction_kind,
        Some(WalTransactionKind::SchedulerTick)
    );
    assert_eq!(Vec::from_iter(piece.submissions), [submission]);
}

#[test]
fn an_attempt_without_a_commit_names_its_submission() {
    let wal_dir = TempWalDir::new();
    let (mut owner, head_key) = read_host(wal_dir.path(), false, true);
    let submission = submit_violator(&mut owner, head_key, b"hello");
    // The pass commits its runtime posture first.
    let piece = piece_of_failed_pass(&mut owner, 1);
    assert_eq!(piece.record_kinds, [WalRecordKind::ActionAttemptRecorded]);
    assert_eq!(
        piece.transaction_kind,
        Some(WalTransactionKind::SchedulerTick)
    );
    assert_eq!(Vec::from_iter(piece.submissions), [submission]);
}

#[test]
fn a_refusal_without_a_commit_names_its_submission() {
    let wal_dir = TempWalDir::new();
    let (mut owner, submission) = refusable_read(wal_dir.path());
    let piece = piece_of_failed_pass(&mut owner, 0);
    assert_eq!(
        piece.record_kinds,
        [WalRecordKind::ActionAdmissionRefusalRecorded]
    );
    assert_eq!(
        piece.transaction_kind,
        Some(WalTransactionKind::SubmissionIntake)
    );
    assert_eq!(Vec::from_iter(piece.submissions), [submission]);
}
