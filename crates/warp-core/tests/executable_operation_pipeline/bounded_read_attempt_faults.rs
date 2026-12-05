// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The failure paths of the attempt-record writer on a filesystem WAL
//! (ruling C016 "Required outcomes", flyingrobots/echo#1370): a failed
//! append then a retry, a commit-marker sync failure then an immediate
//! reopen (Table 17a row U), and a storage refusal before either write of
//! a pass that holds an attempt and a commit. Each unit that makes no
//! commit is a lone violator: its grant lacks `ReadAtoms`, so it aborts and
//! is recorded as one attempt with a tag 9 arm.

#![allow(clippy::unwrap_used, reason = "test fixtures fail loudly")]

use super::bounded_read_abort::{expecting, grant_without_capability, install_grant, violation_of};
use super::bounded_read_reopen::{
    application_basis, bare_host, install_package, naming, read_root_invocation, submit,
};
use warp_core::causal_wal::{FilesystemWalFaultPlan, FilesystemWalFaultTarget};
use warp_core::{
    make_head_id, EchoOperationActionOutcomeV1, EchoOperationEvaluationBasisV1, InboxPolicy,
    PlaybackMode, TrustedRuntimeHost, TrustedRuntimeWalConfig, WriterHead, WriterHeadKey,
};

/// `head` with a second writer head on the same worldline.
fn second_head(head: WriterHeadKey) -> WriterHeadKey {
    WriterHeadKey {
        worldline_id: head.worldline_id,
        head_id: make_head_id("bounded-read-attempt-faults-second"),
    }
}

/// A host on the filesystem WAL at `wal_dir`, with the root's `document`
/// atom `hello` and, with `two_heads`, a second writer head. A fresh log
/// gets the retained package installed; a reopened log recovers it.
fn host(
    wal_dir: &std::path::Path,
    two_heads: bool,
    fresh: bool,
) -> (TrustedRuntimeHost, WriterHeadKey) {
    let (mut owner, head_key) = bare_host(b"hello");
    if two_heads {
        let mut parts = owner.into_parts();
        parts
            .runtime_mut()
            .register_writer_head(WriterHead::with_routing(
                second_head(head_key),
                PlaybackMode::Play,
                InboxPolicy::AcceptAll,
                None,
                false,
            ))
            .expect("the second writer registers");
        owner = TrustedRuntimeHost::from_parts(parts);
    }
    owner
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir))
        .expect("the filesystem WAL opens");
    if fresh {
        install_package(&mut owner);
    }
    (owner, head_key)
}

/// Submits a read on `head_key` whose grant lacks `ReadAtoms`: a lone
/// violator, recorded as an attempt.
/// `expected` makes each violator a distinct submission.
fn submit_violator(
    owner: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
    expected: &[u8],
) -> [u8; 32] {
    let grant = grant_without_capability();
    install_grant(owner, &grant);
    let read = naming(&read_root_invocation(owner, head_key), grant.identity());
    submit(owner, head_key, expecting(&read, expected))
}

fn basis(owner: &TrustedRuntimeHost, head_key: WriterHeadKey) -> EchoOperationEvaluationBasisV1 {
    owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .unwrap()
}

/// The attempt sequence of `submission`'s violation.
fn attempt_sequence(owner: &TrustedRuntimeHost, submission: &[u8; 32]) -> u64 {
    let Some(EchoOperationActionOutcomeV1::Violated(result)) =
        owner.echo_operation_action_outcome_v1(submission)
    else {
        panic!(
            "a violation: {:?}",
            owner.echo_operation_action_outcome_v1(submission)
        );
    };
    result.coordinate().attempt_sequence()
}

/// Item 12: the attempt's own frame append fails (the fault skips the
/// pass's runtime-posture frame, written first); it leaves no record, and
/// the retry on the same host writes it, and the next attempt takes a distinct, later
/// sequence. The log validates and a reopened host reports both sequences.
#[test]
fn a_failed_attempt_append_then_a_retry_takes_distinct_sequences() {
    let wal_dir = super::TempWalDir::new();
    let (first, second, sequences) = {
        let (mut owner, head_key) = host(wal_dir.path(), false, true);
        let first = submit_violator(&mut owner, head_key, b"hello");
        owner
            .inject_runtime_wal_filesystem_fault_for_test(
                FilesystemWalFaultPlan::fail_next(FilesystemWalFaultTarget::AppendFrame).after(1),
            )
            .expect("the fault plan installs");
        assert!(owner.tick_once().is_err(), "the append fails");
        assert!(
            owner.echo_operation_action_outcome_v1(&first).is_none(),
            "the failed append publishes nothing"
        );
        assert!(owner.tick_once().expect("the retry runs").is_empty());
        let second = submit_violator(&mut owner, head_key, b"hellp");
        assert!(owner.tick_once().expect("the next pass runs").is_empty());
        let sequences = [
            attempt_sequence(&owner, &first),
            attempt_sequence(&owner, &second),
        ];
        assert!(
            sequences[0] < sequences[1],
            "distinct sequences: {sequences:?}"
        );
        let recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
        assert_eq!(
            recovered.action_attempt_count_for_test(),
            2,
            "the failed append left no record"
        );
        recovered
            .validate_action_attempts_for_test(&owner)
            .expect("the retried log validates");
        (first, second, sequences)
    };
    let (reopened, _) = host(wal_dir.path(), false, false);
    assert_eq!(
        [
            attempt_sequence(&reopened, &first),
            attempt_sequence(&reopened, &second),
        ],
        sequences
    );
}

/// The length of the WAL's only segment file.
fn segment_length(wal_dir: &std::path::Path) -> u64 {
    let mut files = std::fs::read_dir(wal_dir.join("segments"))
        .unwrap()
        .map(|entry| entry.unwrap().metadata().unwrap().len());
    let length = files.next().expect("one segment");
    assert!(files.next().is_none(), "one segment");
    length
}

/// Item 13, Table 17a row U, for an attempt: the attempt transaction's
/// commit marker is written and its sync fails. The fault skips the pass's
/// runtime-posture marker, which is written first and synced, so it lands
/// on the attempt's own marker.
///
/// Column (i): the live host returns the error, publishes no outcome,
/// leaves the parent and frontier, and refuses later writes. Column (ii):
/// the attempt's bytes stay in the segment. Column (iii): a host that
/// reopens the log at once, in the same process, while the bytes survive,
/// syncs them under its lease and recovers the attempt as committed
/// history: the violation is terminal with attempt sequence 0 and the
/// parent unchanged. The live host and the reopened host disagree, as row
/// U states.
#[test]
fn an_attempt_whose_marker_sync_failed_is_recovered_on_reopen() {
    let wal_dir = super::TempWalDir::new();
    let (read, before, written) = {
        let (mut owner, head_key) = host(wal_dir.path(), false, true);
        let read = submit_violator(&mut owner, head_key, b"hello");
        let before = basis(&owner, head_key);
        let untouched = segment_length(wal_dir.path());
        owner
            .inject_runtime_wal_filesystem_fault_for_test(
                FilesystemWalFaultPlan::fail_next(FilesystemWalFaultTarget::CommitMarkerSync)
                    .after(1),
            )
            .expect("the fault plan installs");
        assert!(owner.tick_once().is_err(), "the marker sync fails");
        assert!(
            owner.echo_operation_action_outcome_v1(&read).is_none(),
            "the live host publishes no outcome"
        );
        assert_eq!(basis(&owner, head_key), before);
        assert!(
            owner.tick_once().is_err(),
            "the live host refuses later writes"
        );
        let written = segment_length(wal_dir.path());
        assert!(written > untouched, "the attempt's bytes are on disk");
        (read, before, written)
    };
    assert_eq!(segment_length(wal_dir.path()), written);
    let (reopened, head_key) = host(wal_dir.path(), false, false);
    assert_eq!(
        reopened
            .runtime_wal()
            .unwrap()
            .recover_read_only()
            .unwrap()
            .action_attempt_count_for_test(),
        1,
        "the surviving attempt is recovered"
    );
    assert_eq!(
        violation_of(&reopened, &read),
        warp_core::EchoOperationViolationV1::CapabilityNotGranted {
            capability: warp_core::EchoOperationViolationCapabilityV1::ReadAtoms,
        }
    );
    assert_eq!(attempt_sequence(&reopened, &read), 0);
    assert_eq!(basis(&reopened, head_key), before);
}

/// Item 15: a pass holding an attempt (a violator on one head) and a commit
/// (a valid read on the other) whose first frame append the filesystem
/// refuses, before either unit's transaction is written.
/// Neither unit is written: the live host publishes neither outcome, the
/// log holds no attempt and no new commit, and a reopened host shows both
/// Actions pending and the parent unchanged.
#[test]
fn a_storage_refusal_before_either_write_records_neither_unit() {
    let wal_dir = super::TempWalDir::new();
    let (violator, committing, before) = {
        let (mut owner, first) = host(wal_dir.path(), true, true);
        let second = second_head(first);
        let violator = submit_violator(&mut owner, first, b"hello");
        let read = read_root_invocation(&owner, second);
        let committing = submit(&mut owner, second, read);
        let before = basis(&owner, second);
        owner
            .inject_runtime_wal_filesystem_fault_for_test(FilesystemWalFaultPlan::fail_next(
                FilesystemWalFaultTarget::AppendFrame,
            ))
            .expect("the fault plan installs");
        assert!(owner.tick_once().is_err(), "the first write is refused");
        for submission in [&violator, &committing] {
            assert!(owner.echo_operation_action_outcome_v1(submission).is_none());
        }
        assert_eq!(basis(&owner, second), before);
        let recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
        assert_eq!(recovered.action_attempt_count_for_test(), 0);
        (violator, committing, before)
    };
    let (reopened, first) = host(wal_dir.path(), true, false);
    for submission in [&violator, &committing] {
        assert!(reopened
            .echo_operation_action_outcome_v1(submission)
            .is_none());
    }
    assert_eq!(basis(&reopened, second_head(first)), before);
}
