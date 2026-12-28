// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! flyingrobots/echo#1227: an effect Action on a host with a runtime WAL is
//! recorded, and a fresh host reopening the WAL recovers exactly its
//! committed state and outcome, without applying it twice. The kill points
//! match the fixed-operation atom-write proof (jedit#420): after durable
//! acceptance and before the Tick, and after the Tick.

mod c022;

use super::*;
use crate::echo_operation::{inject_outside_keys_for_test, inject_oversized_patch_for_test};

/// An exclusive filesystem WAL directory for one test. `create_dir` refuses
/// an existing path, so no run reuses another's WAL; the guard removes the
/// directory and its segments when it drops, after every host on it.
pub(super) struct WalDir(std::path::PathBuf);

impl WalDir {
    pub(super) fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn single_segment_bytes(&self) -> Vec<u8> {
        std::fs::read(segment(self.path())).expect("the WAL segment reads")
    }

    fn seed_single_segment(&self, epochs: &[u8], segment: &[u8]) {
        let segments = self.path().join("segments");
        std::fs::create_dir(&segments).unwrap();
        std::fs::File::create_new(self.path().join("writer-epoch.lock")).unwrap();
        std::fs::write(self.path().join("writer-epochs.ecwal"), epochs).unwrap();
        std::fs::write(segments.join("segment-00000000000000000001.ecwal"), segment).unwrap();
    }
}

impl Drop for WalDir {
    fn drop(&mut self) {
        // Cleanup is best effort: a leftover directory fails no test.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A fresh [`WalDir`] named after `label`, under the system temporary
/// directory.
pub(super) fn wal_dir(label: &str) -> WalDir {
    for ordinal in 0_u64.. {
        let path = std::env::temp_dir().join(format!("echo-effect-wal-{label}-{ordinal}"));
        match std::fs::create_dir(&path) {
            Ok(()) => return WalDir(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => panic!("the WAL directory is creatable: {error}"),
        }
    }
    unreachable!("some ordinal is free")
}

/// The writer before the kill: the profiled link package installed on a
/// filesystem WAL, and one effect Action durably accepted.
fn accepted(dir: &std::path::Path) -> (TrustedRuntimeHost, WriterHeadKey, Hash) {
    let (mut host, head, installed) = host_on(Some(TrustedRuntimeWalConfig::filesystem(dir)));
    let bytes = invocation(&host, head, &installed);
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes).unwrap();
    let submission = host
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("durably submitted")
        .submission_id;
    (host, head, submission)
}

/// A fresh host on the same initial state, with nothing installed, that
/// reopens the WAL at `dir`.
fn reopen(dir: &std::path::Path) -> (TrustedRuntimeHost, WriterHeadKey) {
    bare_host(Some(TrustedRuntimeWalConfig::filesystem(dir)))
}

fn link_count(host: &TrustedRuntimeHost, head: WriterHeadKey) -> usize {
    root_store(host, head)
        .edges_from(&FROM)
        .filter(|edge| edge.id == new_edge())
        .count()
}

/// Kill after the Tick: the fresh host recovers the committed outcome, its
/// charge and observation, the same commit, and the graph with one link.
/// Another Tick applies nothing.
#[test]
fn a_committed_effect_recovers_in_a_fresh_host() {
    let dir = wal_dir("committed");
    let (outcome, after, submission, head) = {
        let (mut host, head, submission) = accepted(dir.path());
        host.tick_once().expect("the Tick runs");
        let outcome = effect_outcome(&host, &submission);
        assert!(
            matches!(outcome.arm(), EchoOperationEffectArmV1::Committed { .. }),
            "the effect commits on a WAL host: {outcome:?}"
        );
        let after = host
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("basis");
        (outcome, after, submission, head)
    };

    let (mut fresh, fresh_head) = reopen(dir.path());
    assert_eq!(fresh_head, head);
    assert_eq!(effect_outcome(&fresh, &submission), outcome);
    let basis = fresh
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    assert_eq!(basis.state_root(), after.state_root());
    assert_eq!(basis.commit_id(), after.commit_id());
    assert_eq!(basis.worldline_tick(), after.worldline_tick());
    assert_eq!(link_count(&fresh, head), 1);

    fresh.tick_once().expect("an idle Tick runs");
    assert_eq!(link_count(&fresh, head), 1, "never applied twice");
    assert_eq!(
        fresh
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("basis")
            .worldline_tick(),
        after.worldline_tick()
    );
}

/// Recovery re-runs package admission, which recomputes `U` (C022 rule 2,
/// flyingrobots/echo#1262). An installation saved under a policy with the
/// scalar maximum `B = U` recovers in a fresh host with its committed
/// effect, and the recovered policy still carries `B`.
#[test]
fn an_installation_saved_with_an_effect_maximum_recovers() {
    let dir = wal_dir("effect-maximum");
    let (outcome, submission, head, package) = {
        let (mut host, head, installed) = host_under(
            Some(TrustedRuntimeWalConfig::filesystem(dir.path())),
            Some(BOUND),
        );
        let bytes = invocation(&host, head, &installed);
        let envelope =
            echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes)
                .unwrap();
        let submission = host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("durably submitted")
            .submission_id;
        host.tick_once().expect("the Tick runs");
        let outcome = effect_outcome(&host, &submission);
        assert!(
            matches!(outcome.arm(), EchoOperationEffectArmV1::Committed { .. }),
            "the effect commits under B: {outcome:?}"
        );
        (outcome, submission, head, installed.package_id())
    };

    let (fresh, fresh_head) = reopen(dir.path());
    assert_eq!(fresh_head, head);
    assert_eq!(effect_outcome(&fresh, &submission), outcome);
    assert_eq!(link_count(&fresh, head), 1);
    let recovered = fresh
        .engine()
        .installed_echo_operation_package(package)
        .expect("the installation recovers");
    assert_eq!(
        recovered.admission_policy().maximum_effect_units(),
        Some(BOUND),
        "the recovered policy keeps B"
    );
}

/// Kill after durable acceptance, before the Tick: the fresh host holds the
/// Action pending, re-admits it, and its Tick commits it exactly once, to
/// the same outcome the uninterrupted writer reaches.
#[test]
fn an_accepted_effect_commits_once_after_a_restart() {
    let dir = wal_dir("accepted");
    let (submission, head) = {
        let (_host, head, submission) = accepted(dir.path());
        (submission, head)
    };
    let reference = {
        let reference_dir = wal_dir("reference");
        let (mut host, _, submission) = accepted(reference_dir.path());
        host.tick_once().expect("the Tick runs");
        effect_outcome(&host, &submission)
    };

    let (mut fresh, _) = reopen(dir.path());
    assert!(fresh
        .echo_operation_action_outcome_v1(&submission)
        .is_none());
    fresh.tick_once().expect("the Tick runs");
    let outcome = effect_outcome(&fresh, &submission);
    assert_eq!(outcome.arm(), reference.arm());
    assert_eq!(outcome.charge(), reference.charge());
    assert_eq!(link_count(&fresh, head), 1);
    drop(fresh);

    // And that commit itself survives a second restart.
    let (again, _) = reopen(dir.path());
    assert_eq!(effect_outcome(&again, &submission), outcome);
    assert_eq!(link_count(&again, head), 1);
}

/// A refused effect (an over-budget, stale or violated arm) is terminal
/// in the WAL too: the stale refusal survives a restart and is not
/// re-decided.
#[test]
fn a_refused_stale_effect_recovers_terminal() {
    let dir = wal_dir("stale");
    let (first, second, head) = {
        let (mut host, head, installed) =
            host_on(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
        let one = invocation_with_steps(&host, head, &installed, 16_384);
        let two = invocation_with_steps(&host, head, &installed, 16_383);
        let mut ids = Vec::new();
        for bytes in [one, two] {
            let envelope =
                echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes)
                    .unwrap();
            ids.push(
                host.app()
                    .submit_intent_with_runtime_wal_ack(envelope)
                    .expect("durably submitted")
                    .submission_id,
            );
        }
        host.tick_once().expect("the first Tick");
        host.tick_once().expect("the second Tick");
        let first = effect_outcome(&host, &ids[0]);
        let second = effect_outcome(&host, &ids[1]);
        // Ingress order follows the submission ids, not the submit order:
        // whichever runs first commits and the other is refused stale.
        let committed = |o: &crate::EchoOperationEffectResultV1| {
            matches!(o.arm(), EchoOperationEffectArmV1::Committed { .. })
        };
        let stale = |o: &crate::EchoOperationEffectResultV1| {
            matches!(o.arm(), EchoOperationEffectArmV1::RefusedStale { .. })
        };
        assert!(
            (committed(&first) && stale(&second)) || (stale(&first) && committed(&second)),
            "one commits and one is refused stale: {first:?} {second:?}"
        );
        ((ids[0], first), (ids[1], second), head)
    };
    let (fresh, _) = reopen(dir.path());
    assert_eq!(effect_outcome(&fresh, &first.0), first.1);
    assert_eq!(effect_outcome(&fresh, &second.0), second.1);
    assert_eq!(link_count(&fresh, head), 1);
}

/// A committed effect's arm retains its observation's digest: the
/// completed evaluation's output, as the oracle evaluates it (#1266 review,
/// deferred item). Recovery re-derives the observation and compares it.
#[test]
fn a_committed_effect_retains_its_observation() {
    let (mut host, head, installed) = host();
    let bytes = invocation(&host, head, &installed);
    let output = oracle_output(&host, head, &installed);
    let submission = submit(&mut host, head, bytes);
    host.tick_once().expect("the Tick runs");
    let EchoOperationEffectArmV1::Committed {
        observation_digest, ..
    } = *effect_outcome(&host, &submission).arm()
    else {
        panic!("the effect commits");
    };
    assert_eq!(
        observation_digest,
        crate::echo_operation::effect_observation_digest_v1(&output)
    );
}

/// A violated effect aborts its unit and is recorded in an attempt record;
/// the fresh host recovers the violation terminal, and nothing committed.
#[test]
fn a_violated_effect_recovers_in_a_fresh_host() {
    let dir = wal_dir("violated");
    let (outcome, before, submission, head) = {
        let (mut host, head, installed) =
            host_on(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
        let bytes = invocation(&host, head, &installed);
        let (invocation_id, _) = oracle(&host, head, &installed, &bytes);
        inject_footprint_mismatch_for_test(invocation_id);
        let before = host
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("basis");
        let envelope =
            echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes)
                .unwrap();
        let submission = host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("durably submitted")
            .submission_id;
        host.tick_once().expect("the Tick runs");
        let outcome = effect_outcome(&host, &submission);
        assert!(matches!(
            outcome.arm(),
            EchoOperationEffectArmV1::Violated(_)
        ));
        (outcome, before, submission, head)
    };
    let (fresh, _) = reopen(dir.path());
    assert_eq!(effect_outcome(&fresh, &submission), outcome);
    assert_eq!(
        fresh
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("basis"),
        before,
        "nothing committed"
    );
    assert_eq!(link_count(&fresh, head), 0);
}

/// Recovery does not trust a recorded effect outcome (C014 to C016): a
/// committed record whose charge, observation or patch digest differs from
/// its re-derivation at the parent, or that claims `PackageChanged`, is refused, and the untouched record is
/// accepted.
#[test]
fn a_corrupted_effect_record_is_refused_by_recovery() {
    let dir = wal_dir("corrupted");
    let (mut host, _, submission) = accepted(dir.path());
    host.tick_once().expect("the Tick runs");
    let recovery = host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("recovers");
    recovery
        .validate_echo_operation_parent_states_for_test(host.runtime(), host.provenance())
        .expect("the untouched record is accepted");
    let corruptions: [fn(&mut crate::EchoOperationEffectResultV1); 4] = [
        // A host refusal the log attests cannot stand in for a commit.
        |result| result.arm = EchoOperationEffectArmV1::PackageChanged,
        |result| result.charge.units = result.charge.units.map(|n| n + 1),
        |result| {
            if let EchoOperationEffectArmV1::Committed {
                observation_digest, ..
            } = &mut result.arm
            {
                observation_digest[0] ^= 1;
            }
        },
        |result| {
            if let EchoOperationEffectArmV1::Committed { patch_digest, .. } = &mut result.arm {
                patch_digest[0] ^= 1;
            }
        },
    ];
    for corrupt in corruptions {
        let mut forged = recovery.clone();
        for (id, _, outcome) in &mut forged.echo_operation_action_outcomes {
            if *id == submission {
                let EchoOperationActionOutcomeV1::Effect(result) = outcome else {
                    panic!("an effect outcome");
                };
                corrupt(result);
            }
        }
        assert!(
            forged
                .validate_echo_operation_parent_states_for_test(host.runtime(), host.provenance())
                .is_err(),
            "a corrupted effect record is refused"
        );
    }
}

/// Commits one effect on a fresh filesystem WAL with `fault` injected for
/// its invocation, then reopens the WAL in a fresh host. Returns the
/// writer's outcome, the reopened host's, and both bases.
fn recover_with_fault(
    label: &str,
    fault: fn(Hash),
) -> (
    crate::EchoOperationEffectResultV1,
    crate::EchoOperationEffectResultV1,
    EchoOperationEvaluationBasisV1,
    EchoOperationEvaluationBasisV1,
) {
    let dir = wal_dir(label);
    let (outcome, before, submission, head) = {
        let (mut host, head, installed) =
            host_on(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
        let bytes = invocation(&host, head, &installed);
        let (invocation_id, _) = oracle(&host, head, &installed, &bytes);
        fault(invocation_id);
        let before = host
            .echo_operation_evaluation_basis_v1(head, application_basis())
            .expect("basis");
        let envelope =
            echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes)
                .unwrap();
        let submission = host
            .app()
            .submit_intent_with_runtime_wal_ack(envelope)
            .expect("durably submitted")
            .submission_id;
        host.tick_once().expect("the Tick runs");
        (
            *effect_outcome(&host, &submission),
            before,
            submission,
            head,
        )
    };
    let (fresh, _) = reopen(dir.path());
    let recovered = *effect_outcome(&fresh, &submission);
    let after = fresh
        .echo_operation_evaluation_basis_v1(head, application_basis())
        .expect("basis");
    (outcome, recovered, before, after)
}

/// A derived footprint outside the selected keys (C019 rule 4) is refused
/// `RefusedOutsideKeys`; the refusal and its charge recover in a fresh
/// host by re-derivation, and nothing is applied.
#[test]
fn an_outside_keys_refusal_recovers_in_a_fresh_host() {
    let (outcome, recovered, before, after) =
        recover_with_fault("outside-keys", inject_outside_keys_for_test);
    assert!(
        matches!(
            outcome.arm(),
            EchoOperationEffectArmV1::RefusedOutsideKeys { .. }
        ),
        "{outcome:?}"
    );
    assert_eq!(recovered, outcome);
    assert_eq!(after.state_root(), before.state_root(), "nothing applied");
}

/// A patch above the Tick's operation limit even alone (C021 rule 6, M1)
/// is refused `BudgetExceeded`; the refusal, its counts and its charge
/// recover in a fresh host, and nothing is applied.
#[test]
fn an_over_budget_refusal_recovers_in_a_fresh_host() {
    let (outcome, recovered, before, after) =
        recover_with_fault("over-budget", inject_oversized_patch_for_test);
    assert!(
        matches!(
            outcome.arm(),
            EchoOperationEffectArmV1::BudgetExceeded { .. }
        ),
        "{outcome:?}"
    );
    assert_eq!(recovered, outcome);
    assert_eq!(after.state_root(), before.state_root(), "nothing applied");
}

/// #1279 Baker Street F-1: a recorded `PackageChanged` is never attested by
/// the log. The package an effect names is installed before its Tick (the
/// log checks the installation order), so a recorded `PackageChanged`
/// contradicts the log and is refused. A refused-outside-keys record
/// rewritten to `PackageChanged` with no charge is refused.
#[test]
fn a_refusal_rewritten_to_package_changed_is_refused() {
    let dir = wal_dir("swapped-refusal");
    let (mut host, head, installed) =
        host_on(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
    let bytes = invocation(&host, head, &installed);
    let (invocation_id, _) = oracle(&host, head, &installed, &bytes);
    inject_outside_keys_for_test(invocation_id);
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes).unwrap();
    let submission = host
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("durably submitted")
        .submission_id;
    host.tick_once().expect("the Tick runs");
    let recovery = host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("recovers");
    recovery
        .validate_echo_operation_parent_states_for_test(host.runtime(), host.provenance())
        .expect("the untouched record is accepted");
    let mut forged = recovery;
    for (id, _, outcome) in &mut forged.echo_operation_action_outcomes {
        if *id == submission {
            let EchoOperationActionOutcomeV1::Effect(result) = outcome else {
                panic!("an effect outcome");
            };
            result.arm = EchoOperationEffectArmV1::PackageChanged;
            result.charge.units = Some(0);
        }
    }
    assert!(forged
        .validate_echo_operation_parent_states_for_test(host.runtime(), host.provenance())
        .is_err());
}

/// As above, in an abort record: a violator rewritten to `PackageChanged`
/// (still kept under the abort) is refused by attempt validation.
#[test]
fn an_abort_violator_rewritten_to_package_changed_is_refused() {
    let dir = wal_dir("swapped-abort");
    let (mut host, head, installed) =
        host_on(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
    let bytes = invocation(&host, head, &installed);
    let (invocation_id, _) = oracle(&host, head, &installed, &bytes);
    inject_footprint_mismatch_for_test(invocation_id);
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes).unwrap();
    host.app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("durably submitted");
    host.tick_once().expect("the Tick runs");
    let recovery = host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("recovers");
    recovery
        .validate_action_attempts_for_test(&host)
        .expect("the untouched abort record is accepted");
    let mut forged = recovery;
    for attempt in &mut forged.action_attempts {
        for member in &mut attempt.record.members {
            if let crate::echo_operation::AttemptArmV1::Terminal {
                arm: crate::echo_operation::TerminalArmV1::Effect(result),
                ..
            } = &mut member.arm
            {
                result.arm = EchoOperationEffectArmV1::PackageChanged;
                result.charge.units = Some(0);
            }
        }
    }
    assert!(forged.validate_action_attempts_for_test(&host).is_err());
}

/// The admission evidence a forger may write into a recorded effect: a
/// flipped policy identity; a policy for a grant the host never held; a
/// maximum budget above the host's, alone or with its policy identity
/// recomputed; a flipped admission identity.
fn admission_forgeries() -> [fn(&mut crate::echo_operation::EchoOperationEffectAdmissionV1); 5] {
    [
        |admission| admission.policy_id[0] ^= 1,
        |admission| {
            admission.policy_id =
                EchoOperationInvocationAdmissionPolicy::new(authority(), [0x0a; 32], budget())
                    .identity();
        },
        |admission| {
            admission.maximum_budget = EchoOperationBudgetV1::new(1 << 40, 1 << 40, 1 << 40);
        },
        |admission| {
            let raised = EchoOperationBudgetV1::new(1 << 40, 1 << 40, 1 << 40);
            admission.maximum_budget = raised;
            admission.policy_id =
                EchoOperationInvocationAdmissionPolicy::new(authority(), GRANT, raised).identity();
        },
        |admission| {
            admission.admission_id =
                crate::EchoOperationInvocationAdmissionIdV1::from_recorded([0xee; 32]);
        },
    ]
}

/// #1279 Baker Street F-6: recovery re-admits a recorded effect against
/// the admission evidence its record retains, as it does a fixed
/// obstruction. A committed effect record
/// whose policy, grant, maximum budget or admission identity is forged is
/// refused; the untouched record is accepted.
#[test]
fn a_committed_effect_with_forged_admission_evidence_is_refused() {
    let dir = wal_dir("forged-admission");
    let (mut host, _, submission) = accepted(dir.path());
    host.tick_once().expect("the Tick runs");
    let recovery = host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("recovers");
    recovery
        .validate_echo_operation_parent_states_for_test(host.runtime(), host.provenance())
        .expect("the untouched record is accepted");
    for (index, forge) in admission_forgeries().into_iter().enumerate() {
        let mut forged = recovery.clone();
        for (id, _, outcome) in &mut forged.echo_operation_action_outcomes {
            if *id == submission {
                let EchoOperationActionOutcomeV1::Effect(result) = outcome else {
                    panic!("an effect outcome");
                };
                forge(&mut result.admission);
            }
        }
        assert!(
            forged
                .validate_echo_operation_parent_states_for_test(host.runtime(), host.provenance())
                .is_err(),
            "forgery {index} is refused"
        );
    }
}

/// As above, for a violator kept terminal in an abort record.
#[test]
fn an_abort_violator_with_forged_admission_evidence_is_refused() {
    let dir = wal_dir("forged-abort-admission");
    let (mut host, head, installed) =
        host_on(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
    let bytes = invocation(&host, head, &installed);
    let (invocation_id, _) = oracle(&host, head, &installed, &bytes);
    inject_footprint_mismatch_for_test(invocation_id);
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes).unwrap();
    host.app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("durably submitted");
    host.tick_once().expect("the Tick runs");
    let recovery = host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("recovers");
    recovery
        .validate_action_attempts_for_test(&host)
        .expect("the untouched abort record is accepted");
    for (index, forge) in admission_forgeries().into_iter().enumerate() {
        let mut forged = recovery.clone();
        for attempt in &mut forged.action_attempts {
            for member in &mut attempt.record.members {
                if let crate::echo_operation::AttemptArmV1::Terminal {
                    arm: crate::echo_operation::TerminalArmV1::Effect(result),
                    ..
                } = &mut member.arm
                {
                    forge(&mut result.admission);
                }
            }
        }
        assert!(
            forged.validate_action_attempts_for_test(&host).is_err(),
            "forgery {index} is refused"
        );
    }
}

/// The WAL's one segment file in `dir`.
fn segment(dir: &std::path::Path) -> std::path::PathBuf {
    let mut segments = std::fs::read_dir(dir.join("segments"))
        .expect("the WAL directory reads")
        .map(|entry| entry.expect("a directory entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("segment-")
                        && std::path::Path::new(name)
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("ecwal"))
                })
        })
        .collect::<Vec<_>>();
    assert_eq!(segments.len(), 1, "one segment: {segments:?}");
    segments.remove(0)
}

/// Each disk record of a segment: its start, kind, and payload range
/// (`ECWALR1!`, kind `u8`, length `u64`, payload, 32-byte digest).
fn disk_records(bytes: &[u8]) -> Vec<(usize, u8, std::ops::Range<usize>)> {
    let mut records = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        assert_eq!(&bytes[at..at + 8], b"ECWALR1!", "a record's magic");
        let kind = bytes[at + 8];
        let len = usize::try_from(u64::from_le_bytes(
            bytes[at + 9..at + 17].try_into().unwrap(),
        ))
        .unwrap();
        let payload = at + 17..at + 17 + len;
        records.push((at, kind, payload.clone()));
        at = payload.end + 32;
    }
    records
}

/// The disk record digest as the store computes it.
fn disk_record_digest(kind: u8, payload: &[u8]) -> Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"echo:causal_wal:disk_record:v1\0");
    hasher.update(&[kind]);
    hasher.update(&(payload.len() as u64).to_le_bytes());
    hasher.update(payload);
    hasher.finalize().into()
}

/// Where the committed effect's tag 12 record starts in `bytes`: its
/// `EOACT004` outcome record whose tag is 12.
fn effect_record_at(bytes: &[u8]) -> usize {
    let found = bytes
        .windows(8)
        .enumerate()
        .filter(|(at, window)| *window == b"EOACT004" && bytes.get(at + 72) == Some(&12))
        .map(|(at, _)| at)
        .collect::<Vec<_>>();
    assert_eq!(found.len(), 1, "one effect outcome record on disk");
    found[0]
}

/// A crash mid-write of the Tick that decided the effect leaves its last
/// disk record partial (a torn tail). The fresh host truncates the tail,
/// holds the Action pending as accepted, and its Tick commits it exactly
/// once, to the outcome the uninterrupted writer reaches.
#[test]
fn a_torn_effect_record_tail_recovers_the_accepted_action() {
    let dir = wal_dir("torn-tail");
    let (reference, submission, head) = {
        let (mut host, head, submission) = accepted(dir.path());
        host.tick_once().expect("the Tick runs");
        (effect_outcome(&host, &submission), submission, head)
    };
    let path = segment(dir.path());
    let bytes = std::fs::read(&path).expect("the segment reads");
    let records = disk_records(&bytes);
    let effect = effect_record_at(&bytes);
    // The effect record's end, from the `EOACT004` layout: the writer's
    // outcome encoded again under the submission and ingress it names.
    let ingress: Hash = bytes[effect + 40..effect + 72].try_into().unwrap();
    let encoded = crate::echo_operation::action_record::encode_outcome_record(
        submission,
        ingress,
        &EchoOperationActionOutcomeV1::Effect(reference.clone()),
        None,
    )
    .expect("the outcome encodes");
    let effect_end = effect + encoded.len();
    assert_eq!(
        &bytes[effect..effect_end],
        &encoded[..],
        "the effect record"
    );
    // Tear the segment inside the final record's payload, after the whole
    // effect record was written: the Tick's transaction is left partial.
    let (_, _, last_payload) = records.last().cloned().expect("a record");
    let torn = usize::midpoint(last_payload.start.max(effect_end), last_payload.end);
    assert!(
        effect_end <= torn && torn < last_payload.end,
        "the tear is after the complete effect record and inside the final payload"
    );
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("the segment opens")
        .set_len(torn as u64)
        .expect("the segment truncates");

    let (mut fresh, _) = reopen(dir.path());
    assert!(
        fresh
            .echo_operation_action_outcome_v1(&submission)
            .is_none(),
        "the torn Tick decided nothing"
    );
    assert_eq!(link_count(&fresh, head), 0);
    fresh.tick_once().expect("the Tick runs");
    let outcome = effect_outcome(&fresh, &submission);
    assert_eq!(outcome.arm(), reference.arm());
    assert_eq!(outcome.charge(), reference.charge());
    assert_eq!(link_count(&fresh, head), 1, "applied exactly once");
}

/// On-disk forgery of a committed effect record: a byte of its retained
/// admission policy flipped in the segment is refused by the record
/// digest, and the same flip with the disk digest recomputed is refused by
/// the embedded frame's own check (#1279 Baker Street F-2). The fresh host
/// does not open on either, and opens on the restored bytes. A forgery
/// that also rewrites every digest is the in-memory case, refused by
/// re-admission above.
#[test]
fn an_on_disk_forged_effect_record_is_refused() {
    let dir = wal_dir("disk-forgery");
    {
        let (mut host, _, _) = accepted(dir.path());
        host.tick_once().expect("the Tick runs");
    }
    let path = segment(dir.path());
    let original = std::fs::read(&path).expect("the segment reads");
    let effect = effect_record_at(&original);
    // `EOACT004`, submission, ingress, tag 12, invocation: then the policy.
    let policy_byte = effect + 8 + 32 + 32 + 1 + 32;
    let (_, kind, payload) = disk_records(&original)
        .into_iter()
        .find(|(_, _, payload)| payload.contains(&policy_byte))
        .expect("the effect's disk record");

    let mut flipped = original.clone();
    flipped[policy_byte] ^= 1;
    std::fs::write(&path, &flipped).expect("the segment writes");
    let disk_error = try_bare_host(Some(TrustedRuntimeWalConfig::filesystem(dir.path())))
        .err()
        .expect("a flipped byte under the disk digest is refused")
        .to_string();

    let digest = disk_record_digest(kind, &flipped[payload.clone()]);
    flipped[payload.end..payload.end + 32].copy_from_slice(&digest);
    std::fs::write(&path, &flipped).expect("the segment writes");
    let frame_error = try_bare_host(Some(TrustedRuntimeWalConfig::filesystem(dir.path())))
        .err()
        .expect("a re-digested forgery is refused")
        .to_string();
    // CodeRabbit (#1279): each forgery is refused at its own layer. The
    // re-digested one passes the disk digest, so its refusal differs.
    assert_ne!(
        frame_error, disk_error,
        "the re-digested forgery is refused by the embedded frame check, not the disk digest"
    );

    std::fs::write(&path, &original).expect("the segment writes");
    let _ = reopen(dir.path());
}

/// flyingrobots/echo#1292: a failed effect's kept observation (#1290)
/// survives WAL recovery. The staged-then-failed program fails after
/// staging an edge write, beside a committing `link` peer, on a filesystem
/// WAL. A fresh host reopens it and recovers the refusal, observation
/// included. Recovery re-evaluates the member and compares the whole
/// outcome, so a record whose kept staged-proposal digest, read digest or
/// staged count differs is refused.
#[test]
fn a_failed_effects_observation_survives_recovery() {
    let dir = wal_dir("failed-observation");
    let (failed, written) = {
        let (mut host, head, link, staged) =
            staged_host(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
        let link_bytes = invocation(&host, head, &link);
        let staged_bytes = invocation_of(&host, head, &staged, 16_384, &staged_input());
        let durable = |host: &mut TrustedRuntimeHost, bytes: Vec<u8>| {
            let envelope =
                echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes)
                    .unwrap();
            host.app()
                .submit_intent_with_runtime_wal_ack(envelope)
                .expect("durably submitted")
                .submission_id
        };
        durable(&mut host, link_bytes);
        let failed = durable(&mut host, staged_bytes);
        host.tick_once().expect("the Tick runs");
        let written = effect_outcome(&host, &failed);
        let EchoOperationEffectArmV1::EvaluationRefused(refusal) = written.arm() else {
            panic!("the failure is terminal: {written:?}");
        };
        assert!(
            refusal.observation().is_some(),
            "the failure keeps its observation"
        );
        let recovery = host
            .runtime_wal()
            .expect("the WAL")
            .recover_read_only()
            .expect("recovers");
        recovery
            .validate_echo_operation_parent_states_for_test(host.runtime(), host.provenance())
            .expect("the untouched record is accepted");
        let forgeries: [fn(&mut crate::EchoOperationEffectFailedObservationV1); 3] = [
            |observation| observation.staged_digest[0] ^= 1,
            |observation| observation.reads_digest[0] ^= 1,
            |observation| observation.staged_count += 1,
        ];
        for forge in forgeries {
            let mut forged = recovery.clone();
            let mut rewritten = 0;
            for (id, _, outcome) in &mut forged.echo_operation_action_outcomes {
                if *id != failed {
                    continue;
                }
                let EchoOperationActionOutcomeV1::Effect(result) = outcome else {
                    panic!("an effect outcome");
                };
                let EchoOperationEffectArmV1::EvaluationRefused(refusal) = &mut result.arm else {
                    panic!("an evaluation refusal");
                };
                forge(refusal.observation.as_mut().expect("an observation"));
                rewritten += 1;
            }
            assert_eq!(rewritten, 1);
            assert!(
                forged
                    .validate_echo_operation_parent_states_for_test(
                        host.runtime(),
                        host.provenance()
                    )
                    .is_err(),
                "a forged observation is refused"
            );
        }
        (failed, written)
    };
    let (fresh, _) = try_bare_host_on(
        Some(TrustedRuntimeWalConfig::filesystem(dir.path())),
        staged_state(),
    )
    .expect("the WAL reopens");
    assert_eq!(effect_outcome(&fresh, &failed), written);
}

#[cfg(not(target_arch = "wasm32"))]
#[path = "../../../tests/support/child_process.rs"]
mod child_process;

#[cfg(not(target_arch = "wasm32"))]
impl WalDir {
    pub(super) fn cwd_child(&self, test: &str) {
        child_process::run_child_phase(
            &std::env::current_exe().unwrap(),
            test,
            "cwd",
            "ECHO_REALM_TEST_ROOT",
            self.path().as_os_str(),
            "ECHO_REALM_PHASE",
            self.path(),
        );
    }

    pub(super) fn enter_child_root() {
        std::env::set_current_dir(std::env::var_os("ECHO_REALM_TEST_ROOT").unwrap()).unwrap();
        std::fs::create_dir("other").unwrap();
    }

    pub(super) fn change_child_directory() {
        std::env::set_current_dir("other").unwrap();
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl WalDir {
    pub(super) fn realm_len(&self) -> u64 {
        std::fs::metadata(self.path().join("realm.wal"))
            .unwrap()
            .len()
    }
    pub(super) fn truncate_realm(&self, len: u64) {
        std::fs::OpenOptions::new()
            .write(true)
            .open(self.path().join("realm.wal"))
            .unwrap()
            .set_len(len)
            .unwrap();
    }
    pub(super) fn block_realm_write(&self) {
        std::fs::create_dir(self.path().join("realm.next")).unwrap();
    }
    pub(super) fn unblock_realm_write(&self) {
        std::fs::remove_dir(self.path().join("realm.next")).unwrap();
    }

    pub(super) fn hold_realm_lease(&self) -> std::fs::File {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(self.path().join("realm.lock"))
            .unwrap();
        file.try_lock().unwrap();
        file
    }

    pub(super) fn remove_realm_image(&self) {
        std::fs::remove_file(self.path().join("realm.wal")).unwrap();
    }

    pub(super) fn remove_realm_lease(&self) {
        std::fs::remove_file(self.path().join("realm.lock")).unwrap();
    }
}
