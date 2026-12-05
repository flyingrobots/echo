// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! flyingrobots/echo#1289: recovery replays a non-committing Tick as a
//! whole, in the writer's order (admission, basis freshness, key selection,
//! evaluation, settlement), and refuses a record that differs from that
//! replay. Each test writes a lawful unit through the real Tick to a
//! filesystem WAL, checks that a fresh host recovers it, and checks that a
//! forgery of it is refused. Each forgery is one a per-member check
//! accepted (the #1279 review threads at b6c2c188).

use super::*;

/// A host on [`mixed_state`] with the link, the bounded-read package and
/// the fixed compare-and-set installed under the read package's authority,
/// so one Action policy (grant A′) admits all three.
fn read_fixed_host(
    dir: &std::path::Path,
) -> (
    TrustedRuntimeHost,
    WriterHeadKey,
    InstalledEchoOperation,
    InstalledEchoOperation,
) {
    let (mut host, head, link) = read_host(dir);
    let fixed = install_fixed(
        &mut host,
        read_authority(),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    );
    (host, head, link, fixed)
}

fn reopen_mixed(dir: &std::path::Path) -> TrustedRuntimeHost {
    try_bare_host_on(
        Some(TrustedRuntimeWalConfig::filesystem(dir)),
        mixed_state(),
    )
    .expect("the WAL reopens")
    .0
}

fn recover(host: &TrustedRuntimeHost) -> TrustedRuntimeWalRecovery {
    host.runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("recovers")
}

fn outcomes(host: &TrustedRuntimeHost, ids: &[Hash]) -> Vec<Option<EchoOperationActionOutcomeV1>> {
    ids.iter()
        .map(|id| host.echo_operation_action_outcome_v1(id).cloned())
        .collect()
}

/// Replaces the arm of member `submission` in every attempt record.
fn rewrite(
    recovery: &TrustedRuntimeWalRecovery,
    submission: Hash,
    arm: &crate::echo_operation::AttemptArmV1,
) -> TrustedRuntimeWalRecovery {
    let mut forged = recovery.clone();
    let mut rewritten = 0;
    for attempt in &mut forged.action_attempts {
        for member in &mut attempt.record.members {
            if member.submission_id == submission {
                member.arm = arm.clone();
                rewritten += 1;
            }
        }
    }
    assert_eq!(rewritten, 1, "one member rewritten");
    forged
}

fn refused_by_replay(forged: &TrustedRuntimeWalRecovery, host: &TrustedRuntimeHost) {
    let error = forged
        .validate_action_attempts_for_test(host)
        .expect_err("the forgery is refused");
    assert!(
        error.to_string().contains("replay"),
        "refused by the unit's replay: {error}"
    );
}

/// CodeRabbit (Major, cause 4 for a fixed Action): a failed bounded read,
/// an effect refused outside its keys and a fixed compare-and-set whose
/// precondition fails make no commit and do not abort. The writer records
/// the fixed Action's obstruction: it is decided before selection and
/// holds nothing. The record recovers; the obstruction rewritten as a key
/// deferral (tag 0, cause 4), which would keep the Action pending, is
/// refused, although the unit holds an effect.
#[test]
fn a_fixed_obstruction_rewritten_as_a_key_deferral_is_refused() {
    let dir = wal_dir();
    let (mut host, head, link, fixed) = read_fixed_host(dir.path());
    let grant = read_grant(head).identity();
    let read = failing_read(&host, head);
    let effect = naming(&invocation_with_steps(&host, head, &link, 16_384), grant);
    crate::echo_operation::inject_outside_keys_for_test(invocation_id(&effect));
    let obstructed = fixed_invocation_with(&host, head, &fixed, grant, b"nope", b"world");
    let ids = [
        durable(&mut host, head, read),
        durable(&mut host, head, effect),
        durable(&mut host, head, obstructed),
    ];
    host.tick_once().expect("the Tick runs");
    assert!(
        matches!(
            host.echo_operation_action_outcome_v1(&ids[2]),
            Some(EchoOperationActionOutcomeV1::Obstructed(_))
        ),
        "the fixed Action is obstructed"
    );
    let written = outcomes(&host, &ids);
    let recovery = recover(&host);
    let [attempt] = &recovery.action_attempts[..] else {
        panic!("one attempt record");
    };
    assert!(!attempt.record.aborts());
    recovery
        .validate_action_attempts_for_test(&host)
        .expect("the untouched record is accepted");
    let forged = rewrite(
        &recovery,
        ids[2],
        &crate::echo_operation::AttemptArmV1::NoArm(
            crate::echo_operation::action_record::NO_ARM_KEY_DEFERRAL,
        ),
    );
    refused_by_replay(&forged, &host);
    drop(host);
    assert_eq!(outcomes(&reopen_mixed(dir.path()), &ids), written);
}

/// Two link effects of one input, refused outside their keys, beside a
/// failed bounded read: no commit, no abort. The first in ingress order is
/// selected and refused; the second interferes with its keys and is
/// deferred (tag 0, cause 4). Returns the host, the effect ids in ingress
/// order and the deferred effect's invocation bytes.
fn two_refused_effects(
    dir: &std::path::Path,
) -> (TrustedRuntimeHost, WriterHeadKey, [Hash; 3], Vec<u8>) {
    let (mut host, head, link) = read_host(dir);
    let grant = read_grant(head).identity();
    let read = failing_read(&host, head);
    let mut effects = [16_384, 16_383]
        .map(|steps| naming(&invocation_with_steps(&host, head, &link, steps), grant));
    effects.sort_by_key(|bytes| ingress(head, bytes));
    for bytes in &effects {
        crate::echo_operation::inject_outside_keys_for_test(invocation_id(bytes));
    }
    let [first, second] = effects;
    let ids = [
        durable(&mut host, head, read),
        durable(&mut host, head, first),
        durable(&mut host, head, second.clone()),
    ];
    host.tick_once().expect("the Tick runs");
    assert!(matches!(
        effect_outcome(&host, &ids[1]).arm(),
        EchoOperationEffectArmV1::RefusedOutsideKeys { .. }
    ));
    assert!(
        host.echo_operation_action_outcome_v1(&ids[2]).is_none(),
        "the second effect is deferred"
    );
    (host, head, ids, second)
}

/// Codex P2 and CodeRabbit (selection of an evaluated effect): in the unit
/// of [`two_refused_effects`], the deferred effect rewritten as the
/// terminal refusal it gets when it is evaluated alone, with its own
/// admission evidence and ticket, is refused: the writer never evaluated
/// it. The untouched record recovers in a fresh host.
#[test]
fn a_deferred_effect_rewritten_as_evaluated_is_refused() {
    let dir = wal_dir();
    let (host, head, ids, second) = two_refused_effects(dir.path());
    let written = outcomes(&host, &ids);
    // The deferred effect's arm when it is the only effect of its unit: a
    // second log on the same state, with the same read and that effect.
    let alone_dir = wal_dir();
    let alone_arm = {
        let (mut alone, alone_head, _) = read_host(alone_dir.path());
        assert_eq!(alone_head, head);
        let read = failing_read(&alone, head);
        durable(&mut alone, head, read);
        let id = durable(&mut alone, head, second);
        assert_eq!(id, ids[2], "the same submission");
        alone.tick_once().expect("the Tick runs");
        let recovery = recover(&alone);
        let member = recovery.action_attempts[0]
            .record
            .members
            .iter()
            .find(|member| member.submission_id == id)
            .expect("the effect is a member")
            .clone();
        assert!(matches!(
            member.arm,
            crate::echo_operation::AttemptArmV1::Terminal {
                arm: crate::echo_operation::TerminalArmV1::Effect(_),
                ..
            }
        ));
        member.arm
    };
    let recovery = recover(&host);
    recovery
        .validate_action_attempts_for_test(&host)
        .expect("the untouched record is accepted");
    let forged = rewrite(&recovery, ids[2], &alone_arm);
    refused_by_replay(&forged, &host);
    drop(host);
    assert_eq!(outcomes(&reopen_mixed(dir.path()), &ids), written);
}

/// CodeRabbit (selection of a pending peer): two link effects of one input;
/// the first in ingress order violates, so the unit aborts, and the second
/// is deferred behind its keys (tag 0, cause 4). The deferral rewritten as
/// a pending tag 130 peer with the output its evaluation gives, and its
/// own admission evidence, is refused: the writer never evaluated it.
#[test]
fn a_deferred_effect_rewritten_as_a_pending_peer_is_refused() {
    let dir = wal_dir();
    let (mut host, head, link) = host_on(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
    let mut effects =
        [16_384, 16_383].map(|steps| invocation_with_steps(&host, head, &link, steps));
    effects.sort_by_key(|bytes| ingress(head, bytes));
    inject_footprint_mismatch_for_test(invocation_id(&effects[0]));
    let [first, second] = effects;
    let deferred_invocation = invocation_id(&second);
    let ids = [
        durable(&mut host, head, first),
        durable(&mut host, head, second),
    ];
    host.tick_once().expect("the Tick runs");
    let written = outcomes(&host, &ids);
    assert!(written[1].is_none(), "the second effect is deferred");
    let recovery = recover(&host);
    let [attempt] = &recovery.action_attempts[..] else {
        panic!("one abort record");
    };
    assert!(attempt.record.aborts());
    let violator_admission = attempt
        .record
        .members
        .iter()
        .find_map(|member| match &member.arm {
            crate::echo_operation::AttemptArmV1::Terminal {
                arm: crate::echo_operation::TerminalArmV1::Effect(result),
                ..
            } => Some(result.admission),
            _ => None,
        })
        .expect("the violator is terminal");
    let deferred = attempt
        .record
        .members
        .iter()
        .find(|member| member.submission_id == ids[1])
        .expect("the deferred effect is a member");
    assert_eq!(
        deferred.arm,
        crate::echo_operation::AttemptArmV1::NoArm(
            crate::echo_operation::action_record::NO_ARM_KEY_DEFERRAL
        )
    );
    let pending = crate::echo_operation::AttemptArmV1::Pending(
        crate::echo_operation::action_record::PendingArmV1::AbortedEffect {
            invocation_id: deferred_invocation,
            admission: crate::echo_operation::EchoOperationEffectAdmissionV1 {
                admission_id:
                    crate::echo_operation::EchoOperationInvocationAdmissionIdV1::from_recorded(
                        deferred.admission_id,
                    ),
                ..violator_admission
            },
            output: oracle_output(&host, head, &link),
        },
    );
    recovery
        .validate_action_attempts_for_test(&host)
        .expect("the untouched record is accepted");
    let forged = rewrite(&recovery, ids[1], &pending);
    refused_by_replay(&forged, &host);
    drop(host);
    let (fresh, _) = reopen_link(dir.path());
    assert_eq!(outcomes(&fresh, &ids), written);
}

/// CodeRabbit (installation order): the attempt record of
/// [`two_refused_effects`] with the link's installation moved to the
/// attempt's own position is refused, as the Tick outcome path refuses an
/// effect whose package was installed at or after its Tick.
#[test]
fn an_attempt_before_its_package_installation_is_refused() {
    let dir = wal_dir();
    let (host, _, ids, second) = two_refused_effects(dir.path());
    let package = inspect_action_invocation_v1(&second)
        .expect("an Action invocation")
        .package_id;
    let recovery = recover(&host);
    recovery
        .validate_action_attempts_for_test(&host)
        .expect("the untouched record is accepted");
    let mut forged = recovery;
    let position = forged.action_attempts[0].position;
    let installed = forged
        .installation_positions
        .get_mut(&package)
        .expect("the link's installation is recorded");
    assert!(*installed < position);
    *installed = position;
    let error = forged
        .validate_action_attempts_for_test(&host)
        .expect_err("an attempt before its package's installation is refused");
    assert!(error.to_string().contains("installed"), "{error}");
    let written = outcomes(&host, &ids);
    drop(host);
    assert_eq!(outcomes(&reopen_mixed(dir.path()), &ids), written);
}

/// Codex P1 (stale refusal with a bad claimed origin): an effect whose
/// claimed basis names a state root no commit had is admitted, refused
/// stale by the Tick (its basis is not the parent's), and recorded. A fresh
/// host reopens that WAL and recovers the refusal: a stale refusal is
/// decided against the parent, not against its claimed origin. A record
/// whose stale refusal names another basis is still refused.
#[test]
fn a_stale_refusal_with_a_bad_claimed_origin_recovers() {
    let dir = wal_dir();
    let (effect, written) = {
        let (mut host, head, link) = host_on(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
        let mut value =
            decode_canonical_cbor_v1(&invocation(&host, head, &link)).expect("canonical");
        *field(field(&mut value, "evaluation_basis"), "state_root") = id([0x5a; 32]);
        let bytes = encode_canonical_cbor_v1(&value).unwrap();
        let effect = durable(&mut host, head, bytes);
        host.tick_once().expect("the Tick runs");
        let written = effect_outcome(&host, &effect);
        assert!(
            matches!(written.arm(), EchoOperationEffectArmV1::RefusedStale { .. }),
            "{written:?}"
        );
        let recovery = recover(&host);
        recovery
            .validate_echo_operation_parent_states_for_test(host.runtime(), host.provenance())
            .expect("the untouched record is accepted");
        let mut forged = recovery;
        for (id, _, outcome) in &mut forged.echo_operation_action_outcomes {
            if *id == effect {
                let EchoOperationActionOutcomeV1::Effect(result) = outcome else {
                    panic!("an effect outcome");
                };
                let EchoOperationEffectArmV1::RefusedStale {
                    evaluation_basis_id,
                } = &mut result.arm
                else {
                    panic!("a stale refusal");
                };
                evaluation_basis_id[0] ^= 1;
            }
        }
        assert!(
            forged
                .validate_echo_operation_parent_states_for_test(host.runtime(), host.provenance())
                .is_err(),
            "a stale refusal naming another basis is refused"
        );
        (effect, written)
    };
    let (fresh, _) = reopen_link(dir.path());
    assert_eq!(effect_outcome(&fresh, &effect), written);
}

/// Codex P2 (void causes): in the unit of [`two_refused_effects`], the
/// selected effect's terminal refusal rewritten as a void member (tag 0,
/// cause 1 or 2) is refused. The writer never voids an effect: a host fault
/// while evaluating one fails the whole Tick.
#[test]
fn an_effect_rewritten_as_void_is_refused() {
    let dir = wal_dir();
    let (host, _, ids, _) = two_refused_effects(dir.path());
    let recovery = recover(&host);
    for cause in [
        crate::echo_operation::action_record::NO_ARM_VOID_LIMIT,
        crate::echo_operation::action_record::NO_ARM_VOID_INFRASTRUCTURE,
    ] {
        let forged = rewrite(
            &recovery,
            ids[1],
            &crate::echo_operation::AttemptArmV1::NoArm(cause),
        );
        let error = forged
            .validate_action_attempts_for_test(&host)
            .expect_err("a void effect is refused");
        assert!(error.to_string().contains("tag 0"), "{error}");
    }
}

/// Codex P1 (unknown claimed worldline): an effect whose claimed basis
/// names a worldline the host never had is admitted and refused stale by
/// the Tick. A fresh host reopens that WAL and recovers the refusal: only
/// the deciding parent's worldline is needed.
#[test]
fn a_stale_refusal_naming_an_unknown_worldline_recovers() {
    let dir = wal_dir();
    let (effect, written) = {
        let (mut host, head, link) = host_on(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
        let mut value =
            decode_canonical_cbor_v1(&invocation(&host, head, &link)).expect("canonical");
        *field(field(&mut value, "evaluation_basis"), "worldline_id") = id([0x5b; 32]);
        let bytes = encode_canonical_cbor_v1(&value).unwrap();
        let effect = durable(&mut host, head, bytes);
        host.tick_once().expect("the Tick runs");
        let written = effect_outcome(&host, &effect);
        assert!(
            matches!(written.arm(), EchoOperationEffectArmV1::RefusedStale { .. }),
            "{written:?}"
        );
        (effect, written)
    };
    let (fresh, _) = reopen_link(dir.path());
    assert_eq!(effect_outcome(&fresh, &effect), written);
}

/// The council ruling on V20 (flyingrobots/echo#1372, 2026-12-05): a
/// bounded read never carries a key deferral. In the unit of
/// [`two_refused_effects`], whose writer-produced record holds a lawful key
/// deferral (the second effect), the failed bounded read rewritten as a key
/// deferral is refused for V20. With V20 removed, the unit replay of
/// flyingrobots/echo#1289 still refuses it (the overlap).
#[test]
fn a_bounded_read_key_deferral_is_refused_for_v20() {
    use crate::echo_operation::reader_predicate::{
        disable_reader_predicate_for_test, ReaderPredicateV1 as Pred,
    };
    let dir = wal_dir();
    let (host, _, ids, _) = two_refused_effects(dir.path());
    let recovery = recover(&host);
    recovery
        .validate_action_attempts_for_test(&host)
        .expect("the writer's record, with its effect's key deferral, is accepted");
    let forged = rewrite(
        &recovery,
        ids[0],
        &crate::echo_operation::AttemptArmV1::NoArm(
            crate::echo_operation::action_record::NO_ARM_KEY_DEFERRAL,
        ),
    );
    let error = forged
        .validate_action_attempts_for_test(&host)
        .expect_err("a bounded read's key deferral is refused");
    assert!(
        error
            .to_string()
            .contains("V20: a bounded-read member records a tag 0 key deferral"),
        "{error}"
    );
    let _off = disable_reader_predicate_for_test(Pred::V20);
    refused_by_replay(&forged, &host);
}
