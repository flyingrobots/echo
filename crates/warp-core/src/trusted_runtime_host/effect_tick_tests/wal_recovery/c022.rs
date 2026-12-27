// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Recovery and failed publication under C022 installation checks.

use super::*;
use crate::causal_wal::{FilesystemWalFaultPlan, FilesystemWalFaultTarget, WalStoreError};

#[test]
fn failed_tick_append_preserves_the_recovered_effect_maximum() {
    let dir = wal_dir("maximum-rollback");
    let (submission, package) = {
        let (mut host, head, installed) = host_under(
            Some(TrustedRuntimeWalConfig::filesystem(dir.path())),
            Some(BOUND),
        );
        let envelope = echo_operation_action_envelope_v1(
            IngressTarget::ExactHead { key: head },
            invocation(&host, head, &installed),
        )
        .unwrap();
        let ack = host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .unwrap();
        (ack.submission_id, installed.package_id())
    };
    let (mut host, head) = reopen(dir.path());
    host.inject_runtime_wal_filesystem_fault_for_test(FilesystemWalFaultPlan::fail_next(
        FilesystemWalFaultTarget::AppendFrame,
    ))
    .unwrap();
    let error = host.tick_once().expect_err("the append must fail");
    assert!(
        matches!(
            &error,
            TrustedRuntimeHostError::Wal(TrustedRuntimeWalError::Store(WalStoreError::Io(message)))
                if message.contains("injected filesystem WAL append_frame failure")
        ),
        "{error:?}"
    );
    assert!(host.echo_operation_action_outcome_v1(&submission).is_none());
    assert_eq!(link_count(&host, head), 0);
    let retained = host
        .engine()
        .installed_echo_operation_package(package)
        .unwrap();
    assert_eq!(
        retained.admission_policy().maximum_effect_units(),
        Some(BOUND)
    );
    host.tick_once().expect("retry after rollback");
    assert!(matches!(
        effect_outcome(&host, &submission).arm(),
        EchoOperationEffectArmV1::Committed { .. }
    ));
    assert_eq!(link_count(&host, head), 1);
}

const PRIOR_SUBMISSION: Hash = [
    45, 94, 216, 83, 86, 151, 250, 62, 69, 122, 120, 245, 120, 41, 20, 138, 207, 133, 182, 70, 121,
    232, 170, 227, 71, 248, 161, 97, 12, 13, 18, 221,
];
const PRIOR_COMMIT: Hash = [
    89, 220, 218, 39, 150, 204, 247, 216, 168, 40, 226, 190, 57, 217, 74, 56, 16, 28, 50, 80, 67,
    121, 47, 189, 181, 49, 166, 8, 166, 115, 22, 107,
];
const PRIOR_ROOT: Hash = [
    174, 142, 223, 103, 70, 224, 58, 38, 33, 83, 3, 42, 207, 193, 170, 101, 96, 226, 38, 215, 94,
    209, 229, 156, 58, 145, 185, 221, 184, 34, 246, 118,
];

/// The three identities and the tick come from the original writer.
#[test]
fn a_pre_recomputation_link_recovers_exactly_once() {
    let dir = wal_dir("prior-link");
    dir.seed_single_segment(
        include_bytes!("../../../../tests/fixtures/c022-2801f9d9/writer-epochs.ecwal"),
        include_bytes!(
            "../../../../tests/fixtures/c022-2801f9d9/segment-00000000000000000001.ecwal"
        ),
    );
    let (mut host, head) = reopen(dir.path());
    let (submission, commit, root) = (PRIOR_SUBMISSION, PRIOR_COMMIT, PRIOR_ROOT);
    let check = |host: &TrustedRuntimeHost| {
        let basis = host
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .unwrap();
        assert_eq!(basis.commit_id(), commit);
        assert_eq!(basis.state_root(), root);
        assert_eq!(basis.worldline_tick().as_u64(), 1);
        assert_eq!(link_count(host, head), 1);
        assert!(matches!(
            effect_outcome(host, &submission).arm(),
            EchoOperationEffectArmV1::Committed { .. }
        ));
    };
    check(&host);
    host.tick_once().expect("idle tick");
    check(&host);
}

/// Submit a different edge through the recovered link operation. The source
/// still points to TARGET, so the new edge is a self-link at TARGET.
fn append_second_link(host: &mut TrustedRuntimeHost, head: WriterHeadKey) -> Hash {
    let installed = host
        .engine()
        .installed_echo_operation_packages()
        .find(|package| package.operation_coordinate() == OPERATION)
        .expect("the original link installation recovers");
    assert_eq!(
        installed.admission_policy().maximum_effect_units(),
        Some(BOUND)
    );
    let mut payload = decode_canonical_cbor_v1(&input()).unwrap();
    *field(&mut payload, "fromId") = id(TARGET.0);
    *field(&mut payload, "edgeId") = id(second_edge().0);
    let input = encode_canonical_cbor_v1(&payload).unwrap();
    let bytes = invocation_of(host, head, installed, 16_384, &input);
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes).unwrap();
    let submission = host
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .unwrap()
        .submission_id;
    host.tick_once().expect("commit the second link");
    submission
}

fn second_edge() -> EdgeId {
    crate::content_address_v1::slot_edge_id(ROOT_WARP, TARGET, EDGE_TYPE)
}

fn committed_record(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    submission: Hash,
    index: u64,
) -> (
    Box<crate::EchoOperationEffectResultV1>,
    crate::ProvenanceEntry,
) {
    let outcome = effect_outcome(host, &submission);
    assert!(matches!(
        outcome.arm(),
        EchoOperationEffectArmV1::Committed { .. }
    ));
    let Some(EchoOperationActionCoordinateV1::Commit(commit)) = outcome.coordinate() else {
        panic!("expected a commit for {submission:?}");
    };
    let entry = crate::ProvenanceStore::entry(
        host.provenance(),
        head.worldline_id,
        crate::WorldlineTick::from_raw(index),
    )
    .expect("the original commit is retained");
    assert_eq!(commit.commit_id(), entry.expected.commit_hash);
    let receipt = entry.tick_receipt.as_ref().unwrap();
    assert_eq!(receipt.entries().len(), 1);
    assert_eq!(
        receipt.entries()[0].disposition,
        crate::TickReceiptDisposition::Applied
    );
    (outcome, entry)
}

#[test]
fn a_historical_link_and_a_new_link_survive_a_second_restart() {
    let dir = wal_dir("mixed-link");
    let segment_bytes = include_bytes!(
        "../../../../tests/fixtures/c022-2801f9d9/segment-00000000000000000001.ecwal"
    );
    dir.seed_single_segment(
        include_bytes!("../../../../tests/fixtures/c022-2801f9d9/writer-epochs.ecwal"),
        segment_bytes,
    );
    let (mut host, head) = reopen(dir.path());
    let basis = |host: &TrustedRuntimeHost| {
        host.echo_operation_evaluation_basis_v1(head, application_basis())
            .unwrap()
    };
    let first = basis(&host);
    assert_eq!(first.commit_id(), PRIOR_COMMIT);
    assert_eq!(first.state_root(), PRIOR_ROOT);
    assert_eq!(first.worldline_tick().as_u64(), 1);
    assert_eq!(link_count(&host, head), 1);
    assert_eq!(root_store(&host, head).edges_from(&TARGET).count(), 0);
    let old = committed_record(&host, head, PRIOR_SUBMISSION, 0);
    assert_eq!(old.1.expected.commit_hash, PRIOR_COMMIT);
    assert_eq!(old.1.expected.state_root, PRIOR_ROOT);

    let submission = append_second_link(&mut host, head);
    assert_ne!(submission, PRIOR_SUBMISSION);
    let new = committed_record(&host, head, submission, 1);
    assert_ne!(new.0.invocation_id(), old.0.invocation_id());
    let second = basis(&host);
    assert_eq!(second.worldline_tick().as_u64(), 2);
    assert_eq!(second.commit_id(), new.1.expected.commit_hash);
    assert_eq!(second.state_root(), new.1.expected.state_root);
    // TARGET lies outside the reachable root. Distinguish commits and
    // inspect the two actual edges even when the root is unchanged.
    assert_ne!(second.commit_id(), first.commit_id());
    let stored = dir.single_segment_bytes();
    assert!(stored.starts_with(segment_bytes) && stored.len() > segment_bytes.len());
    let check = |host: &TrustedRuntimeHost| {
        assert_eq!(basis(host), second);
        assert_eq!(committed_record(host, head, PRIOR_SUBMISSION, 0), old);
        assert_eq!(committed_record(host, head, submission, 1), new);
        let store = root_store(host, head);
        for (from, edge) in [(FROM, new_edge()), (TARGET, second_edge())] {
            let mut edges = store.edges_from(&from);
            let actual = edges.next().unwrap();
            assert_eq!((actual.id, actual.to, actual.ty), (edge, TARGET, EDGE_TYPE));
            assert!(edges.next().is_none());
        }
    };
    check(&host);
    drop(host);
    let (mut fresh, recovered_head) = reopen(dir.path());
    assert_eq!(recovered_head, head);
    check(&fresh);
    fresh.tick_once().expect("idle tick after mixed recovery");
    check(&fresh);
    assert!(dir.single_segment_bytes().starts_with(&stored));
}
