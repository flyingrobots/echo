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

/// The three identities and the tick come from the original writer.
#[test]
fn a_pre_recomputation_link_recovers_exactly_once() {
    let dir = wal_dir("prior-link");
    let segments = dir.path().join("segments");
    std::fs::create_dir(&segments).unwrap();
    std::fs::File::create_new(dir.path().join("writer-epoch.lock")).unwrap();
    std::fs::write(
        dir.path().join("writer-epochs.ecwal"),
        include_bytes!("../../../../tests/fixtures/c022-2801f9d9/writer-epochs.ecwal"),
    )
    .unwrap();
    std::fs::write(
        segments.join("segment-00000000000000000001.ecwal"),
        include_bytes!(
            "../../../../tests/fixtures/c022-2801f9d9/segment-00000000000000000001.ecwal"
        ),
    )
    .unwrap();
    let (mut host, head) = reopen(dir.path());
    let submission: Hash = [
        45, 94, 216, 83, 86, 151, 250, 62, 69, 122, 120, 245, 120, 41, 20, 138, 207, 133, 182, 70,
        121, 232, 170, 227, 71, 248, 161, 97, 12, 13, 18, 221,
    ];
    let commit: Hash = [
        89, 220, 218, 39, 150, 204, 247, 216, 168, 40, 226, 190, 57, 217, 74, 56, 16, 28, 50, 80,
        67, 121, 47, 189, 181, 49, 166, 8, 166, 115, 22, 107,
    ];
    let root: Hash = [
        174, 142, 223, 103, 70, 224, 58, 38, 33, 83, 3, 42, 207, 193, 170, 101, 96, 226, 38, 215,
        94, 209, 229, 156, 58, 145, 185, 221, 184, 34, 246, 118,
    ];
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
