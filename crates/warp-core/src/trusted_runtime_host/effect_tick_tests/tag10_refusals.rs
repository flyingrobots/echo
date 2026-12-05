// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! flyingrobots/echo#1389: the three effect admission refusals that recovery
//! can prove from retained data have a tag 10 form (C016 N2 rule 7). On a
//! host with a runtime WAL each is written, terminal live, and terminal in a
//! fresh host that reopens the WAL.

use super::wal_recovery::wal_dir;
use super::*;
use crate::echo_operation::EchoOperationInvocationAdmissionErrorKind as Kind;

/// Admits and installs `(bytes, identity)` under `policy` on `host`.
fn install(
    host: &mut TrustedRuntimeHost,
    policy: &EchoOperationAdmissionPolicy,
    bytes: Vec<u8>,
) -> InstalledEchoOperation {
    let admitted = host
        .admit_echo_operation_package(policy, bytes)
        .expect("the package is admitted");
    host.install_admitted_echo_operation_package(admitted)
        .expect("installation")
}

/// The policy for `identity` with the link's effect host policy.
fn policy_with_host(identity: Hash) -> EchoOperationAdmissionPolicy {
    EchoOperationAdmissionPolicy::exact(identity, OPERATION, authority(), budget())
        .with_effect_host_policy(EchoOperationEffectHostPolicyV1::new(
            MAX_RANGE_EDGES,
            NODE_TYPE,
            limits(),
        ))
}

/// `bytes` with its `semantic_budget` field removed.
fn without_semantic_budget(bytes: &[u8]) -> Vec<u8> {
    let Value::Map(fields) = decode_canonical_cbor_v1(bytes).expect("canonical") else {
        panic!("an invocation is a map");
    };
    let fields = fields
        .into_iter()
        .filter(|(key, _)| *key != t("semantic_budget"))
        .collect();
    encode_canonical_cbor_v1(&Value::Map(fields)).unwrap()
}

/// Submits `bytes` with a durable acknowledgement, runs one pass, and checks
/// the Action is refused `expected` and terminal, and that the WAL holds one
/// tag 10 record for it with `(code, cause)` and flag 1; then a fresh host on the
/// same WAL holds the same terminal refusal and a pass leaves it refused.
fn assert_written_and_terminal(
    dir: &std::path::Path,
    mut host: TrustedRuntimeHost,
    head: WriterHeadKey,
    bytes: Vec<u8>,
    expected: Kind,
    (code, cause): (u8, Option<u8>),
) {
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes).unwrap();
    let submission = host
        .app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("durably submitted")
        .submission_id;
    host.tick_once().expect("the pass runs");
    assert_eq!(
        host.echo_operation_action_admission_obstruction_v1(&submission),
        Some(expected)
    );
    assert!(
        host.echo_operation_action_admission_refusal_is_terminal_v1(&submission),
        "the refusal is written and terminal"
    );
    let durable = host
        .runtime_wal
        .as_ref()
        .expect("a WAL host")
        .recover_read_only()
        .expect("the WAL reads back")
        .admission_refusals;
    let records: Vec<_> = durable
        .iter()
        .map(|refusal| &refusal.record)
        .filter(|record| record.submission_id == submission)
        .collect();
    assert_eq!(records.len(), 1, "one durable tag 10 record");
    assert_eq!(
        (records[0].code, records[0].cause, records[0].identity_flag),
        (code, cause, 1)
    );
    drop(host);
    let (mut fresh, _) = bare_host(Some(TrustedRuntimeWalConfig::filesystem(dir)));
    assert_eq!(
        fresh.echo_operation_action_admission_obstruction_v1(&submission),
        Some(expected)
    );
    assert!(fresh.echo_operation_action_admission_refusal_is_terminal_v1(&submission));
    fresh.tick_once().expect("a pass on the fresh host runs");
    assert!(fresh
        .echo_operation_action_outcome_v1(&submission)
        .is_none());
    assert!(fresh.echo_operation_action_admission_refusal_is_terminal_v1(&submission));
}

/// Code 16: an effect invocation with no semantic budget against an
/// installation whose package carries no effect profile.
#[test]
fn a_missing_effect_profile_refusal_is_written_and_terminal() {
    let dir = wal_dir("tag10-16");
    let (mut host, head) = bare_host(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
    let bytes = hex::decode(PACKAGE.trim()).expect("retained hex");
    let identity = hash(b"echo:operation-package:v1\0", &bytes);
    let installed = install(&mut host, &policy_with_host(identity), bytes);
    let invocation = without_semantic_budget(&invocation(&host, head, &installed));
    assert_written_and_terminal(
        dir.path(),
        host,
        head,
        invocation,
        Kind::EffectProfileMetadataMissing,
        (16, None),
    );
}

/// Code 17: a profiled effect with an adequate budget and an input that
/// passes the installed input contract, whose declared key names an input
/// field the input does not hold.
#[test]
fn an_unavailable_effect_keys_refusal_is_written_and_terminal() {
    let dir = wal_dir("tag10-17");
    let (mut host, head) = bare_host(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
    let declaration = encode_canonical_cbor_v1(&map(vec![(
        "keys",
        Value::Array(vec![map(vec![
            ("mode", Value::Integer(1)),
            ("warp", input_path(&["absent"])),
        ])]),
    )]))
    .unwrap();
    let (bytes, identity) = profiled_package_from(PACKAGE, declaration, BOUND);
    let installed = install(&mut host, &policy_with_host(identity), bytes);
    let invocation = invocation(&host, head, &installed);
    assert_written_and_terminal(
        dir.path(),
        host,
        head,
        invocation,
        Kind::EffectKeysUnavailable,
        (17, None),
    );
}

/// Code 3 cause 3: a profiled effect that passes every preceding check,
/// key selection included, against an installation whose admission policy
/// has no effect host policy.
#[test]
fn a_missing_effect_host_policy_refusal_is_written_and_terminal() {
    let dir = wal_dir("tag10-3-3");
    let (mut host, head) = bare_host(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
    let (bytes, identity) = profiled_package_under(authority());
    let policy = EchoOperationAdmissionPolicy::exact(identity, OPERATION, authority(), budget());
    let installed = install(&mut host, &policy, bytes);
    let invocation = invocation(&host, head, &installed);
    assert_written_and_terminal(
        dir.path(),
        host,
        head,
        invocation,
        Kind::ExecutionUnavailable,
        (3, Some(3)),
    );
}
