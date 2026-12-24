// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! What the report of a log's unfinished pieces names when the write of a
//! decision has no commit (flyingrobots/echo#1837): a Tick, an attempt and an
//! admission refusal. Each names the submission whose decision was lost. And
//! which committed refusals the report marks.

use super::bounded_read_attempt_faults::{host as read_host, submit_violator};
use super::bounded_read_observation::{install_admission_only, refusable_read, reopen};
use super::{
    action_invocation, admit_fixture_operation, digest, fixture_host, install_fixture_operation,
    invocation_policy,
};
use super::{TempWalDir, TrustedRuntimeHost};
use warp_core::causal_wal::{
    canonical_segment_path, FilesystemWalFaultPlan, FilesystemWalFaultTarget, WalPieceContents,
    WalRecordKind, WalSegmentId, WalTransactionKind,
};
use warp_core::{
    EchoOperationBudgetV1, EchoOperationInvocationAdmissionPolicy, EchoOperationPreparationV1,
    IngressTarget, InstalledEchoOperation, LateGrantRefusal, NodeKey, StorageObservation,
    TrustedRuntimeHostError, TrustedRuntimeWalConfig, TrustedRuntimeWalError, UnfinishedWork,
    WriterHeadKey,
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

/// Lets `skipped` commits through and fails the next one after its record is
/// durable, while nobody can read the log.
#[cfg(unix)]
fn fail_unreadably<T>(
    owner: &mut TrustedRuntimeHost,
    wal_dir: &TempWalDir,
    skipped: u32,
    write: impl FnOnce(&mut TrustedRuntimeHost) -> T,
) -> T {
    use std::fs::{read, set_permissions, Permissions};
    use std::os::unix::fs::PermissionsExt;
    owner
        .inject_runtime_wal_filesystem_fault_for_test(
            FilesystemWalFaultPlan::fail_next(FilesystemWalFaultTarget::CommitMarkerSynced)
                .after(skipped),
        )
        .expect("the fault plan installs");
    let segment = canonical_segment_path(wal_dir.path(), WalSegmentId::from_raw(1));
    set_permissions(&segment, Permissions::from_mode(0o200)).expect("the mode is set");
    assert!(
        read(&segment).is_err(),
        "this test needs a user whom file modes bind"
    );
    let result = write(owner);
    set_permissions(&segment, Permissions::from_mode(0o600)).expect("the mode is set");
    result
}

/// The storage failed: the host has no report, and `next` says so too.
#[cfg(unix)]
fn assert_storage_failed(owner: &TrustedRuntimeHost, next: &TrustedRuntimeHostError) {
    let report = unfinished(owner);
    assert!(
        matches!(report, StorageObservation::Indeterminate(_)),
        "{report:?}"
    );
    let expected = TrustedRuntimeWalError::StorageFailed.to_string();
    assert!(next.to_string().contains(&expected), "{next:?}");
}

fn count(owner: &TrustedRuntimeHost, kind: WalTransactionKind) -> usize {
    let commits = owner.runtime_wal().expect("the log is open").commits();
    let of_kind = commits.iter().filter(|it| it.transaction_kind == kind);
    of_kind.count()
}

#[cfg(unix)]
#[test]
fn an_unreadable_log_after_a_failed_refusal_fails_the_storage() {
    let wal_dir = TempWalDir::new();
    let (mut owner, submission) = refusable_read(wal_dir.path());
    fail_unreadably(&mut owner, &wal_dir, 0, |owner| owner.tick_once().is_err());
    let next = owner.tick_once().expect_err("no further pass");
    assert_storage_failed(&owner, &next);
    drop(owner);
    let (owner, _) = reopen(wal_dir.path());
    assert!(owner.echo_operation_action_admission_refusal_is_terminal_v1(&submission));
}

#[cfg(unix)]
#[test]
fn an_unreadable_log_after_a_failed_attempt_fails_the_storage() {
    let wal_dir = TempWalDir::new();
    let (mut owner, head_key) = read_host(wal_dir.path(), false, true);
    submit_violator(&mut owner, head_key, b"hello");
    // The pass commits its runtime posture first.
    let failed = fail_unreadably(&mut owner, &wal_dir, 1, |owner| owner.tick_once().is_err());
    assert!(failed);
    let next = owner.tick_once().expect_err("no further pass");
    assert_storage_failed(&owner, &next);
    drop(owner);
    let (owner, _) = read_host(wal_dir.path(), false, true);
    assert_eq!(count(&owner, WalTransactionKind::SchedulerTick), 1);
}

#[cfg(unix)]
#[test]
fn an_unreadable_log_after_a_failed_installation_fails_the_storage() {
    let wal_dir = TempWalDir::new();
    let host = || {
        let (mut owner, _, _) = fixture_host();
        owner
            .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
            .expect("the filesystem WAL opens");
        owner
    };
    let mut owner = host();
    let admitted = admit_fixture_operation(&mut owner);
    fail_unreadably(&mut owner, &wal_dir, 0, |owner| {
        owner
            .install_admitted_echo_operation_package(admitted)
            .expect_err("the installation is not published");
    });
    let admitted = admit_fixture_operation(&mut owner);
    let next = owner
        .install_admitted_echo_operation_package(admitted)
        .expect_err("no further installation");
    let expected = TrustedRuntimeWalError::StorageFailed.to_string();
    assert!(next.to_string().contains(&expected), "{next:?}");
    assert!(matches!(
        unfinished(&owner),
        StorageObservation::Indeterminate(_)
    ));
    drop(owner);
    let mut owner = host();
    let installed = owner.runtime_wal().expect("the log is open").commits();
    assert_eq!(installed.len(), 1, "it was on storage once");
    install_fixture_operation(&mut owner);
    let installed = owner.runtime_wal().expect("the log is open").commits();
    assert_eq!(installed.len(), 1, "and is not written again");
}

#[cfg(unix)]
#[test]
fn an_unreadable_log_after_a_failed_operation_tick_fails_the_storage() {
    let wal_dir = TempWalDir::new();
    let (mut owner, head_key, node) = fixture_host();
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the filesystem WAL opens");
    let installed = install_fixture_operation(&mut owner);
    let bytes = action_invocation(&owner, &installed, head_key, node, b"before", b"after");
    let commit = |owner: &mut TrustedRuntimeHost| {
        let admitted = owner
            .admit_echo_operation_invocation(&invocation_policy(), &bytes)
            .expect("the invocation is admitted");
        let EchoOperationPreparationV1::Prepared(prepared) =
            owner.prepare_echo_operation_v1(admitted)
        else {
            panic!("the operation prepares");
        };
        owner
            .commit_prepared_echo_operation_v1(prepared)
            .expect_err("the operation is not published")
    };
    fail_unreadably(&mut owner, &wal_dir, 0, commit);
    let next = commit(&mut owner);
    let expected = TrustedRuntimeWalError::StorageFailed.to_string();
    assert!(next.to_string().contains(&expected), "{next:?}");
    assert!(matches!(
        unfinished(&owner),
        StorageObservation::Indeterminate(_)
    ));
    drop(owner);
    let (mut owner, _, _) = fixture_host();
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the filesystem WAL opens again");
    let commits = owner.runtime_wal().expect("the log is open").commits();
    assert_eq!(commits.len(), 2, "the installation, and the operation once");
}
