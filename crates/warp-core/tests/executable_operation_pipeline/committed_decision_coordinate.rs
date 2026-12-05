// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The decision coordinate of a committed Action outcome through the public
//! tick (flyingrobots/echo#1084; C003 I3).

use super::*;

/// Submits one fixed update per node on one head, ticks once and returns
/// the WAL directory, the host, the head, each submission and the one step.
fn commit_fixed_actions(
    nodes: &[(&'static [u8], &'static [u8])],
) -> (
    TempWalDir,
    TrustedRuntimeHost,
    WriterHeadKey,
    Vec<[u8; 32]>,
    warp_core::StepRecord,
) {
    let (mut host, head_key, first_node, second_node) = fixture_host_with_bare_node(
        make_node_id("operation-fixture-second"),
        make_type_id("operation-fixture-node"),
        Some((make_type_id("operation-fixture-atom"), b"second-before")),
    );
    let wal_dir = TempWalDir::new();
    host.enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("the fixture WAL opens");
    let installed = install_fixture_operation(&mut host);
    host.install_echo_operation_action_admission_policy_v1(invocation_policy());
    let mut submissions = Vec::new();
    for (node, (before, after)) in [first_node, second_node].into_iter().zip(nodes) {
        let invocation = action_invocation(&host, &installed, head_key, node, before, after);
        let envelope = warp_core::echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head_key },
            invocation,
        )
        .expect("each invocation is one canonical Action envelope");
        submissions.push(
            host.app()
                .submit_intent_with_runtime_wal_ack(envelope)
                .expect("each Action is accepted")
                .submission_id,
        );
    }
    let steps = host.tick_once().expect("the scheduler commits the Actions");
    assert_eq!(steps.len(), 1, "one Tick decides every Action");
    let step = steps[0].clone();
    (wal_dir, host, head_key, submissions, step)
}

fn committed_coordinate(
    host: &TrustedRuntimeHost,
    submission_id: &[u8; 32],
) -> warp_core::EchoOperationActionDecisionCoordinateV1 {
    let Some(EchoOperationActionOutcomeV1::Committed(receipt)) =
        host.echo_operation_action_outcome_v1(submission_id)
    else {
        panic!("the Action has one committed outcome");
    };
    receipt
        .decision_coordinate()
        .expect("the committed outcome names its deciding Tick")
}

#[test]
fn committed_outcome_carries_decision_coordinate() {
    let (_wal_dir, host, head_key, submissions, step) =
        commit_fixed_actions(&[(b"before", b"after")]);
    let coordinate = committed_coordinate(&host, &submissions[0]);
    let tick_receipt_digest = host
        .runtime()
        .worldlines()
        .get(&head_key.worldline_id)
        .expect("the committed worldline remains available")
        .state()
        .tick_history()
        .last()
        .expect("the commit is retained")
        .1
        .digest();

    assert_eq!(coordinate.writer_head(), head_key);
    assert_eq!(coordinate.worldline_tick_after(), step.worldline_tick_after);
    assert_eq!(coordinate.commit_global_tick(), step.commit_global_tick);
    assert_eq!(coordinate.commit_id(), step.commit_hash);
    assert_eq!(coordinate.tick_receipt_digest(), tick_receipt_digest);
    assert_eq!(coordinate.member_index(), 0);
}

#[test]
fn two_committed_fixed_candidates_have_distinct_member_indexes() {
    let (_wal_dir, host, _, submissions, step) = commit_fixed_actions(&[
        (b"before", b"first-after"),
        (b"second-before", b"second-after"),
    ]);
    assert_eq!(step.admitted_count, 2);
    let mut indexes = submissions
        .iter()
        .map(|submission_id| {
            let coordinate = committed_coordinate(&host, submission_id);
            assert_eq!(coordinate.commit_id(), step.commit_hash);
            coordinate.member_index()
        })
        .collect::<Vec<_>>();
    indexes.sort_unstable();
    assert_eq!(indexes, vec![0, 1]);
}

#[test]
fn committed_decision_coordinate_survives_wal_recovery() {
    let (wal_dir, host, _, submissions, _) = commit_fixed_actions(&[(b"before", b"after")]);
    let coordinate = committed_coordinate(&host, &submissions[0]);
    drop(host);
    let (mut recovered, _, _) = fixture_host();
    recovered
        .enable_runtime_wal(TrustedRuntimeWalConfig::filesystem(wal_dir.path()))
        .expect("a fresh host recovers the committed Action");
    assert_eq!(
        committed_coordinate(&recovered, &submissions[0]),
        coordinate
    );
}

#[cfg(feature = "host_test")]
#[test]
fn forged_committed_member_index_is_refused() {
    let (_wal_dir, host, _, submissions, _) = commit_fixed_actions(&[(b"before", b"after")]);
    let mut forged = host
        .runtime_wal()
        .expect("the fixture retains its WAL")
        .recover_read_only()
        .expect("the honest WAL recovers");
    forged
        .validate_echo_operation_action_outcomes_for_test()
        .expect("the honest outcomes validate");
    forged.replace_echo_operation_action_decision_member_index_for_test(submissions[0], 1);
    assert!(matches!(
        forged.validate_echo_operation_action_outcomes_for_test(),
        Err(TrustedRuntimeWalError::SchedulerTickBatchMismatch)
    ));
}
