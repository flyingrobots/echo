// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The O10 abort of a settlement unit through the public tick
//! (flyingrobots/echo#1087; ruling C016 N3, Table 67), on the retained
//! compiler-produced package. It runs in CI's `host_test` lane of this
//! target, because the recovery checks it calls exist only under
//! `host_test`.
//!
//! Every step is the production entry point: package admission and
//! installation, the installed grant and policy, `submit_intent_with_runtime_wal_ack`,
//! `tick_once`, `echo_operation_action_outcome_v1` and the WAL's recovery.
//! The expected arms come from Table 67: the violator is `RefusedViolation`
//! (tag 9) and terminal; an evaluated fixed peer stays pending (tag 129,
//! sub-tag 1 for a candidate that would have committed, sub-tag 2 for a
//! language-class result).

#![allow(clippy::unwrap_used, reason = "test fixtures fail loudly")]

use super::bounded_read_reopen::{
    application_basis, bare_host, document, install_fixed_on_root, install_package, naming,
    profile_digest, read_root_invocation, root, runtime_host, submit,
};
use warp_core::{
    EchoBoundedReadAuthorizationV1, EchoBoundedReadGrantV1, EchoOperationActionOutcomeV1,
    EchoOperationBudgetV1, EchoOperationInvocationAdmissionPolicy,
    EchoOperationViolationCapabilityV1, EchoOperationViolationV1, TrustedRuntimeHost,
    WriterHeadKey,
};

/// A lawful grant with no capability, over the whole worldline: a read under
/// it needs `ReadAtoms` and lacks it (C009 Table 61, grant B).
pub(super) fn grant_without_capability() -> EchoBoundedReadGrantV1 {
    EchoBoundedReadGrantV1::new(
        vec![],
        vec![EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: super::bounded_read_reopen::worldline(),
        }],
    )
    .expect("a grant with no capability is lawful")
}

pub(super) fn install_grant(owner: &mut TrustedRuntimeHost, grant: &EchoBoundedReadGrantV1) {
    owner
        .install_bounded_read_admission_v1(
            EchoOperationInvocationAdmissionPolicy::new(
                profile_digest("echo.operation.authority.explicit-read-view/v1"),
                grant.identity(),
                EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
            ),
            grant.clone(),
        )
        .expect("the policy and grant agree");
}

/// A fixed compare-and-set on the root's `document` atom, expecting
/// `expected` and writing `world`, naming `identity` as its authority.
pub(super) fn fixed_invocation(
    owner: &TrustedRuntimeHost,
    fixed: &warp_core::InstalledEchoOperation,
    head_key: WriterHeadKey,
    identity: [u8; 32],
    expected: &[u8],
) -> Vec<u8> {
    // The application basis is the stored value, `hello`: the precondition
    // is what differs.
    let basis = owner
        .echo_operation_evaluation_basis_v1(
            head_key,
            warp_core::echo_operation_anchored_node_application_basis_v1(
                root(),
                document(),
                b"hello",
            ),
        )
        .expect("Echo resolves the fixed operation's basis");
    warp_core::EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        fixed.package_id(),
        fixed.operation_coordinate(),
        basis,
        identity,
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        root(),
        warp_core::echo_operation_atom_value_digest_v1(document(), expected),
        b"world".to_vec(),
    )
    .to_canonical_bytes()
    .expect("the fixed invocation encodes")
}

/// A host with the retained package and a fixed operation installed, under
/// a grant without capability. Returns the violating read, a fixed
/// operation that would commit and a fixed operation whose precondition
/// fails (a language-class result).
fn aborting_unit(
    owner: &mut TrustedRuntimeHost,
    head_key: WriterHeadKey,
) -> ([u8; 32], [u8; 32], [u8; 32]) {
    let fixed = install_fixed_on_root(owner);
    let grant = grant_without_capability();
    install_grant(owner, &grant);
    let identity = grant.identity();
    let read = naming(&read_root_invocation(owner, head_key), identity);
    let would_commit = fixed_invocation(owner, &fixed, head_key, identity, b"hello");
    let precondition_fails = fixed_invocation(owner, &fixed, head_key, identity, b"nope");
    (
        submit(owner, head_key, read),
        submit(owner, head_key, would_commit),
        submit(owner, head_key, precondition_fails),
    )
}

pub(super) fn violation_of(
    owner: &TrustedRuntimeHost,
    submission: &[u8; 32],
) -> EchoOperationViolationV1 {
    let Some(EchoOperationActionOutcomeV1::Violated(result)) =
        owner.echo_operation_action_outcome_v1(submission)
    else {
        panic!(
            "a violation: {:?}",
            owner.echo_operation_action_outcome_v1(submission)
        );
    };
    result.violation().clone()
}

/// C016 Table 67 and N3, through the public tick: a read whose grant lacks
/// `ReadAtoms` is `Violated(CapabilityNotGranted(ReadAtoms))`; its unit
/// aborts, so nothing commits and the parent and frontier stay; a fixed
/// peer that would have committed and a fixed peer whose precondition fails
/// stay pending (tags 129/1 and 129/2) and are decided in a later unit.
#[test]
fn missing_read_capability_aborts_the_unit() {
    let (mut owner, head_key) = runtime_host();
    let (read, would_commit, precondition_fails) = aborting_unit(&mut owner, head_key);
    let schema = application_basis();
    let before = owner
        .echo_operation_evaluation_basis_v1(head_key, schema)
        .expect("the basis before the pass");

    let steps = owner.tick_once().expect("the pass runs");

    assert!(steps.is_empty(), "an aborted unit makes no commit");
    let after = owner
        .echo_operation_evaluation_basis_v1(head_key, schema)
        .expect("the basis after the pass");
    assert_eq!(after, before, "no parent or frontier advance (C004 S4)");
    assert_eq!(
        violation_of(&owner, &read),
        EchoOperationViolationV1::CapabilityNotGranted {
            capability: EchoOperationViolationCapabilityV1::ReadAtoms,
        }
    );
    let Some(EchoOperationActionOutcomeV1::Violated(result)) =
        owner.echo_operation_action_outcome_v1(&read)
    else {
        unreachable!("checked above");
    };
    assert_eq!(result.coordinate().parent_commit_id(), before.commit_id());
    assert_eq!(
        result.coordinate().parent_frontier_tick(),
        before.worldline_tick()
    );
    for peer in [would_commit, precondition_fails] {
        assert!(
            owner.echo_operation_action_outcome_v1(&peer).is_none(),
            "an evaluated peer of an aborted unit has no terminal outcome"
        );
        assert!(owner
            .echo_operation_action_admission_obstruction_v1(&peer)
            .is_none());
    }
    let recovered = owner
        .runtime_wal()
        .expect("the in-memory WAL is open")
        .recover_read_only()
        .expect("the log scan accepts the abort record");
    assert_eq!(recovered.action_attempt_count_for_test(), 1);
    let mut arms = recovered.action_attempt_member_arms_for_test(0);
    arms.sort();
    assert_eq!(arms, ["129/1", "129/2", "9"], "Table 67's arms");
    recovered
        .validate_action_attempts_for_test(&owner)
        .expect("recovery attests the abort record");

    // The pending peers return to the inbox: the next unit holds no
    // bounded read and no violator, so it commits the one and refuses the
    // other.
    let steps = owner.tick_once().expect("the next pass runs");
    assert_eq!(steps.len(), 1, "the later unit commits");
    assert!(matches!(
        owner.echo_operation_action_outcome_v1(&would_commit),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
    assert!(matches!(
        owner.echo_operation_action_outcome_v1(&precondition_fails),
        Some(EchoOperationActionOutcomeV1::Obstructed(_))
    ));
    assert_eq!(
        violation_of(&owner, &read),
        EchoOperationViolationV1::CapabilityNotGranted {
            capability: EchoOperationViolationCapabilityV1::ReadAtoms,
        },
        "the violator stays terminal"
    );
}

/// A violator alone is a unit of one: it aborts, records one `RefusedViolation`
/// and leaves the parent and the frontier where they were.
#[test]
fn a_lone_violator_is_refused_and_recorded() {
    let (mut owner, head_key) = runtime_host();
    let grant = grant_without_capability();
    install_grant(&mut owner, &grant);
    let read = naming(&read_root_invocation(&owner, head_key), grant.identity());
    let read = submit(&mut owner, head_key, read);
    let before = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .unwrap();
    assert!(owner.tick_once().expect("the pass runs").is_empty());
    assert_eq!(
        owner
            .echo_operation_evaluation_basis_v1(head_key, application_basis())
            .unwrap(),
        before
    );
    assert_eq!(
        violation_of(&owner, &read),
        EchoOperationViolationV1::CapabilityNotGranted {
            capability: EchoOperationViolationCapabilityV1::ReadAtoms,
        }
    );
    let recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    assert_eq!(recovered.action_attempt_member_arms_for_test(0), ["9"]);
}

/// C016 N4: a host reopened from its log reports the same outcomes. The
/// violator is `Violated` with the same violation and coordinate, and the
/// pending peers have no outcome, as before.
#[test]
fn reopening_an_aborted_unit_gives_identical_outcomes() {
    let wal_dir = super::TempWalDir::new();
    let (read, would_commit, precondition_fails, before, violated) = {
        let (mut owner, head_key) = bare_host(b"hello");
        owner
            .enable_runtime_wal(warp_core::TrustedRuntimeWalConfig::filesystem(
                wal_dir.path(),
            ))
            .expect("the filesystem WAL opens");
        install_package(&mut owner);
        let (read, would_commit, precondition_fails) = aborting_unit(&mut owner, head_key);
        owner.tick_once().expect("the pass runs");
        let before = owner
            .echo_operation_evaluation_basis_v1(head_key, application_basis())
            .unwrap();
        let violated = owner.echo_operation_action_outcome_v1(&read).cloned();
        assert!(matches!(
            violated,
            Some(EchoOperationActionOutcomeV1::Violated(_))
        ));
        (read, would_commit, precondition_fails, before, violated)
    };

    let (mut reopened, head_key) = bare_host(b"hello");
    reopened
        .enable_runtime_wal(warp_core::TrustedRuntimeWalConfig::filesystem(
            wal_dir.path(),
        ))
        .expect("a fresh writer host activates against the abort record");
    assert_eq!(
        reopened.echo_operation_action_outcome_v1(&read).cloned(),
        violated
    );
    for peer in [would_commit, precondition_fails] {
        assert!(reopened.echo_operation_action_outcome_v1(&peer).is_none());
    }
    assert_eq!(
        reopened
            .echo_operation_evaluation_basis_v1(head_key, application_basis())
            .unwrap(),
        before
    );
}

/// Recovers `owner`'s log, applies `tamper` to its one attempt record, and
/// shows that recovery refuses it for the predicate `expected` names.
fn refused(
    owner: &TrustedRuntimeHost,
    tamper: warp_core::ActionAttemptTamperForTest,
    expected: &str,
) {
    let mut recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    recovered
        .validate_action_attempts_for_test(owner)
        .expect("the untampered record validates");
    recovered.tamper_action_attempt_for_test(0, tamper);
    let error = recovered
        .validate_action_attempts_for_test(owner)
        .expect_err("the tampered record is refused");
    assert!(
        error.to_string().contains(expected),
        "{tamper:?} is refused for {expected:?}, got {error}"
    );
}

/// Table 70, through recovery of a real abort record: each rejection vector
/// changes one recorded field of the violation and violates one predicate
/// alone. V8: a capability that is not the first the grant lacks. V10: an
/// adapter breach that is not a read step of the plan in its aperture (the
/// read is site 1 with maximum `M`; the record's own grant lacks the
/// capability, so no breach of it is a step the plan takes). V13: a bound
/// that is not the admitted bound. V14: a primitive the plan fires and the
/// tariff prices.
#[test]
fn violation_rejection_vectors() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (mut owner, head_key) = runtime_host();
    let grant = grant_without_capability();
    install_grant(&mut owner, &grant);
    let read = naming(&read_root_invocation(&owner, head_key), grant.identity());
    submit(&mut owner, head_key, read);
    owner.tick_once().expect("the pass runs");
    for (tamper, expected) in [
        (Tamper::ViolationCapability(1), "V8"),
        (Tamper::ViolationCapability(2), "V8"),
        (
            Tamper::ViolationAdapterBreach {
                site: 1,
                maximum: 1_048_576,
                warp: root().warp_id.0,
                node: root().local_id.0,
            },
            "V10",
        ),
        (
            Tamper::ViolationChargeExceedsBound {
                charge: 1_048_586,
                bound: 1_048_585,
            },
            "V13",
        ),
        (Tamper::ViolationUnpriced(12), "V14"),
    ] {
        refused(&owner, tamper, expected);
    }
}

/// `invocation` with its input's `expected` bytes replaced by `expected`.
pub(super) fn expecting(invocation: &[u8], expected: &[u8]) -> Vec<u8> {
    use echo_edict_canonical::{
        decode_canonical_cbor_v1 as decode, encode_canonical_cbor_v1 as encode,
        CanonicalValueV1 as Value,
    };
    let Value::Map(mut fields) = decode(invocation).expect("canonical invocation") else {
        panic!("an invocation is a map");
    };
    for (key, value) in &mut fields {
        if *key == Value::Text("application_input_bytes".to_owned()) {
            let Value::Bytes(input) = value.clone() else {
                panic!("the input is bytes");
            };
            let Value::Map(mut input) = decode(&input).expect("canonical input") else {
                panic!("the input is a map");
            };
            for (name, field) in &mut input {
                if *name == Value::Text("expected".to_owned()) {
                    *field = Value::Bytes(expected.to_vec());
                }
            }
            *value = Value::Bytes(encode(&Value::Map(input)).expect("the input encodes"));
        }
    }
    encode(&Value::Map(fields)).expect("the invocation encodes")
}

/// C016 N3, N4 rule 1 and the writer's own basis rule: a compare-and-set
/// whose origin predates an unrelated commit keeps a valid dependency-scoped
/// basis (#837) and fails its precondition beside a violating read. It is
/// recorded pending (129/2), and recovery re-derives it under the same
/// corroborated origin the writer used, in the log scan and on reopen.
#[test]
fn a_dependency_scoped_fixed_peer_beside_a_violator_reopens() {
    let wal_dir = super::TempWalDir::new();
    let (mut owner, head_key) = bare_host(b"hello");
    owner
        .enable_runtime_wal(warp_core::TrustedRuntimeWalConfig::filesystem(
            wal_dir.path(),
        ))
        .expect("the filesystem WAL opens");
    install_package(&mut owner);
    let fixed = install_fixed_on_root(&mut owner);
    let without = grant_without_capability();
    // The peer is built on the origin basis, before any commit.
    let peer_invocation = fixed_invocation(&owner, &fixed, head_key, without.identity(), b"nope");
    // An unrelated commit: a read of the root writes nothing.
    let first_read = read_root_invocation(&owner, head_key);
    let first = submit(&mut owner, head_key, first_read);
    owner.tick_once().expect("the first pass runs");
    assert!(matches!(
        owner.echo_operation_action_outcome_v1(&first),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
    let before = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .unwrap();

    install_grant(&mut owner, &without);
    let violator = naming(&read_root_invocation(&owner, head_key), without.identity());
    let violator = submit(&mut owner, head_key, violator);
    let peer = submit(&mut owner, head_key, peer_invocation);
    assert!(owner.tick_once().expect("the abort pass runs").is_empty());
    assert!(
        owner
            .echo_operation_action_admission_obstruction_v1(&peer)
            .is_none(),
        "the stale peer is admitted"
    );
    assert!(owner.echo_operation_action_outcome_v1(&peer).is_none());
    assert!(matches!(
        owner.echo_operation_action_outcome_v1(&violator),
        Some(EchoOperationActionOutcomeV1::Violated(_))
    ));
    let recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    let last = recovered.action_attempt_count_for_test() - 1;
    let mut arms = recovered.action_attempt_member_arms_for_test(last);
    arms.sort();
    assert_eq!(arms, ["129/2", "9"]);
    recovered
        .validate_action_attempts_for_test(&owner)
        .expect("recovery re-derives the peer under the writer's basis rule");
    drop(recovered);
    drop(owner);

    let (mut reopened, head_key) = bare_host(b"hello");
    reopened
        .enable_runtime_wal(warp_core::TrustedRuntimeWalConfig::filesystem(
            wal_dir.path(),
        ))
        .expect("a fresh writer host activates against the abort record");
    assert!(matches!(
        reopened.echo_operation_action_outcome_v1(&violator),
        Some(EchoOperationActionOutcomeV1::Violated(_))
    ));
    assert!(reopened.echo_operation_action_outcome_v1(&peer).is_none());
    assert_eq!(
        reopened
            .echo_operation_evaluation_basis_v1(head_key, application_basis())
            .unwrap(),
        before
    );
}

/// V8 resolves the grant the INVOCATION named: a record naming grant A in its
/// invocation but carrying grant B's digest is refused for the digest, with
/// both grants durably in the log. (The in-crate vector in
/// `violation_record_tests` pins the capability the substitution would
/// otherwise validate.)
#[test]
fn a_violation_carrying_another_grants_digest_is_refused() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (mut owner, head_key) = runtime_host();
    // A read naming grant A, accepted durably and never decided: the host's
    // policy has moved to grant B, so its admission is refused.
    let without = grant_without_capability();
    install_grant(&mut owner, &without);
    let names_a = read_root_invocation(&owner, head_key);
    let first = submit(&mut owner, head_key, names_a);
    let violator = naming(&read_root_invocation(&owner, head_key), without.identity());
    submit(&mut owner, head_key, violator);
    owner.tick_once().expect("the abort pass runs");
    assert!(owner.echo_operation_action_outcome_v1(&first).is_none());
    let mut recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    let last = recovered.action_attempt_count_for_test() - 1;
    recovered
        .validate_action_attempts_for_test(&owner)
        .expect("the untampered record validates");
    // The member becomes the undecided read, which names grant A (it holds
    // `ReadAtoms`), and carries grant B's digest (it lacks it): every
    // custody check holds and V8 on grant B passes, so only the binding of
    // the digest to the invocation's own grant can refuse the record.
    recovered.tamper_action_attempt_for_test(
        last,
        Tamper::AdoptInvocation {
            submission: first,
            grant_digest: without.identity(),
        },
    );
    let error = recovered
        .validate_action_attempts_for_test(&owner)
        .expect_err("another grant's digest is refused");
    assert!(
        error
            .to_string()
            .contains("not the one its invocation names"),
        "{error}"
    );
}

/// C016 N6-b confines the abort rule to units that hold a bounded read. An
/// abort record whose members are all fixed is refused, though its grammar
/// and its abort matrix are legal.
#[test]
fn an_abort_with_no_bounded_read_is_refused() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (mut owner, head_key) = runtime_host();
    aborting_unit(&mut owner, head_key);
    owner.tick_once().expect("the pass runs");
    let mut recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    recovered
        .validate_action_attempts_for_test(&owner)
        .expect("the untampered record validates");
    recovered.tamper_action_attempt_for_test(0, Tamper::FixedOnlyAbort);
    let error = recovered
        .validate_action_attempts_for_test(&owner)
        .expect_err("a fixed-only abort is refused");
    assert!(
        error.to_string().contains("holds no bounded read"),
        "{error}"
    );
}

/// One vector per tag 0 cause (C016 "Required outcomes"): cause 2, an
/// infrastructure interruption (the injected void stands for a transient
/// `HostAllocationFailed`) beside a violator, is kept void and recorded
/// with cause 2, not the operational limit's cause 1; it reopens as
/// recorded.
#[test]
fn an_infrastructure_void_beside_a_violator_is_cause_two() {
    let (mut owner, head_key) = runtime_host();
    let without = grant_without_capability();
    install_grant(&mut owner, &without);
    let base = naming(&read_root_invocation(&owner, head_key), without.identity());
    let first = submit(&mut owner, head_key, base.clone());
    let second = submit(&mut owner, head_key, expecting(&base, b"hellp"));
    owner.inject_bounded_read_void_for_test();
    assert!(owner.tick_once().expect("the pass runs").is_empty());
    let pending = [first, second]
        .into_iter()
        .filter(|read| owner.echo_operation_action_outcome_v1(read).is_none())
        .count();
    assert_eq!(pending, 1, "the void read stays pending");
    let recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    let mut arms = recovered.action_attempt_member_arms_for_test(0);
    arms.sort();
    assert_eq!(arms, ["0/2", "9"]);
    recovered
        .validate_action_attempts_for_test(&owner)
        .expect("recovery accepts the void member as recorded");
}

/// The mixed abort of `a_dependency_scoped_fixed_peer_beside_a_violator_reopens`
/// on an in-memory log, for the vectors that change the corroborated fixed
/// peer's record. Returns the host and the abort record's index.
fn corroborated_peer_abort() -> (TrustedRuntimeHost, usize) {
    let (mut owner, head_key) = runtime_host();
    let fixed = install_fixed_on_root(&mut owner);
    let without = grant_without_capability();
    let peer_invocation = fixed_invocation(&owner, &fixed, head_key, without.identity(), b"nope");
    let first_read = read_root_invocation(&owner, head_key);
    submit(&mut owner, head_key, first_read);
    owner.tick_once().expect("the first pass runs");
    install_grant(&mut owner, &without);
    let violator = naming(&read_root_invocation(&owner, head_key), without.identity());
    submit(&mut owner, head_key, violator);
    submit(&mut owner, head_key, peer_invocation);
    owner.tick_once().expect("the abort pass runs");
    let last = owner
        .runtime_wal()
        .unwrap()
        .recover_read_only()
        .unwrap()
        .action_attempt_count_for_test()
        - 1;
    (owner, last)
}

fn refused_at(
    owner: &TrustedRuntimeHost,
    index: usize,
    tamper: warp_core::ActionAttemptTamperForTest,
    expected: &str,
) {
    let mut recovered = owner.runtime_wal().unwrap().recover_read_only().unwrap();
    recovered
        .validate_action_attempts_for_test(owner)
        .expect("the untampered record validates");
    recovered.tamper_action_attempt_for_test(index, tamper);
    let error = recovered
        .validate_action_attempts_for_test(owner)
        .expect_err("the tampered record is refused");
    assert!(
        error.to_string().contains(expected),
        "{tamper:?} is refused for {expected:?}, got {error}"
    );
}

/// V2 with the writer's own basis predicate: a fixed peer whose
/// dependency-scoped basis the scheduler accepted (a corroborated origin)
/// decides its precondition, so it is never `BasisChanged`. A record that
/// holds it as a terminal `BasisChanged` is refused; it would lose the
/// peer's retry.
#[test]
fn a_corroborated_fixed_peer_is_not_recorded_as_basis_changed() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (owner, last) = corroborated_peer_abort();
    refused_at(&owner, last, Tamper::PeerBasisChanged, "V2");
}

/// Every tag 0 cause against a fixed member in an abort (V20): causes 1 and 2
/// (a void attempt) and cause 3 (an aperture stop) are a bounded read's
/// only, and a fixed member's key deferral (cause 4) never appears in an
/// aborting record.
#[test]
fn a_fixed_member_records_no_tag_zero_cause() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (owner, last) = corroborated_peer_abort();
    for cause in 1..=4 {
        refused_at(
            &owner,
            last,
            Tamper::PeerNoArm(cause),
            "V20: a fixed member records a tag 0",
        );
    }
}

/// C016 N1 rule 7: an abort's parent is the commit current at its position,
/// and the direct seam is a commit too. A fixed commit through the direct
/// seam, then an abort at that commit, validates, and the host reopens.
#[test]
fn an_abort_at_a_direct_commit_reopens() {
    let wal_dir = super::TempWalDir::new();
    let (mut owner, head_key) = bare_host(b"hello");
    owner
        .enable_runtime_wal(warp_core::TrustedRuntimeWalConfig::filesystem(
            wal_dir.path(),
        ))
        .expect("the filesystem WAL opens");
    install_package(&mut owner);
    let fixed = install_fixed_on_root(&mut owner);
    let without = grant_without_capability();
    let policy = EchoOperationInvocationAdmissionPolicy::new(
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        without.identity(),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    );
    let direct = fixed_invocation(&owner, &fixed, head_key, without.identity(), b"hello");
    let admitted = owner
        .admit_echo_operation_invocation(&policy, &direct)
        .expect("the direct route admits the fixed operation");
    let warp_core::EchoOperationPreparationV1::Prepared(prepared) =
        owner.prepare_echo_operation_v1(admitted)
    else {
        panic!("the fixed operation prepares");
    };
    owner
        .commit_prepared_echo_operation_v1(prepared)
        .expect("the direct seam commits");
    let committed = owner
        .echo_operation_evaluation_basis_v1(head_key, application_basis())
        .unwrap();

    install_grant(&mut owner, &without);
    let violator = naming(&read_root_invocation(&owner, head_key), without.identity());
    let violator = submit(&mut owner, head_key, violator);
    assert!(owner.tick_once().expect("the abort pass runs").is_empty());
    let Some(EchoOperationActionOutcomeV1::Violated(result)) =
        owner.echo_operation_action_outcome_v1(&violator)
    else {
        panic!("a violation");
    };
    assert_eq!(
        result.coordinate().parent_commit_id(),
        committed.commit_id()
    );
    owner
        .runtime_wal()
        .unwrap()
        .recover_read_only()
        .unwrap()
        .validate_action_attempts_for_test(&owner)
        .expect("the abort's parent is the direct commit");
    drop(owner);

    let (mut reopened, head_key) = bare_host(b"hello");
    reopened
        .enable_runtime_wal(warp_core::TrustedRuntimeWalConfig::filesystem(
            wal_dir.path(),
        ))
        .expect("a fresh writer host activates against the abort at the direct commit");
    assert!(matches!(
        reopened.echo_operation_action_outcome_v1(&violator),
        Some(EchoOperationActionOutcomeV1::Violated(_))
    ));
    assert_eq!(
        reopened
            .echo_operation_evaluation_basis_v1(head_key, application_basis())
            .unwrap(),
        committed
    );
}

/// A fixed peer's admission evidence is re-admitted exactly as the writer
/// admitted it: altering only its policy identity, or only its maximum
/// budget, while keeping the member's `admission_id`, is refused, for a peer
/// that would have committed (129/1) and for a class-4 fixed violator beside
/// the bounded-read violator.
#[test]
fn a_fixed_peers_altered_admission_evidence_is_refused() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (mut owner, head_key) = runtime_host();
    aborting_unit(&mut owner, head_key);
    owner.tick_once().expect("the pass runs");
    for invariant in [false, true] {
        for budget in [false, true] {
            refused_at(
                &owner,
                0,
                Tamper::AlterPeerAdmission { invariant, budget },
                "not bound to its member",
            );
        }
    }
}

/// C016 "Required outcomes", a reconciliation failure: the abort record's
/// member list matches the writer's replay of its unit, and only one arm
/// body differs, the would-commit peer's (129/1) prepared patch digest.
/// Every member check holds, so the unit's replay alone refuses it.
#[test]
fn a_record_differing_from_its_replay_in_one_arm_body_is_refused() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    let (mut owner, head_key) = runtime_host();
    aborting_unit(&mut owner, head_key);
    owner.tick_once().expect("the pass runs");
    refused_at(
        &owner,
        0,
        Tamper::PeerPreparedPatchDigest,
        "differs from the writer's replay of its unit",
    );
}

/// The reader-predicate gate's overlap at the host (flyingrobots/echo#1372;
/// C016 N4 rule 6): V2's and V20's rejection vectors are each refused for
/// their own predicate, and with that check removed the unit replay of
/// flyingrobots/echo#1289 still refuses the record. V2 is proved alone at
/// `validate_fixed_arm` (`basis_refusal_predicate_is_proved_by_a_mutation`
/// in the crate).
#[test]
fn peer_predicates_overlap_the_unit_replay() {
    use warp_core::ActionAttemptTamperForTest as Tamper;
    use warp_core::{disable_reader_predicate_for_test, ReaderPredicateV1 as Pred};
    let (owner, last) = corroborated_peer_abort();
    for (tamper, predicate) in [
        (Tamper::PeerBasisChanged, Pred::V2),
        (Tamper::PeerNoArm(4), Pred::V20),
    ] {
        refused_at(&owner, last, tamper, predicate.label());
        let _off = disable_reader_predicate_for_test(predicate);
        refused_at(&owner, last, tamper, "differs from the writer's replay");
    }
}

/// C016 Required outcomes (flyingrobots/echo#1372): a recovery vector that
/// changes only one FE identity of a recorded language-class result (tag
/// 4), the invocation id or the installed operation id, is refused. The
/// unit holds a read that commits and a fixed compare-and-set whose
/// precondition fails, so the fixed result is tag 4 under the commit's
/// coordinate; the untampered log recovers.
#[test]
fn a_changed_fixed_evidence_identity_is_refused() {
    let (mut owner, head_key) = runtime_host();
    let fixed = install_fixed_on_root(&mut owner);
    let identity = super::bounded_read_reopen::grant().identity();
    let read = read_root_invocation(&owner, head_key);
    let precondition_fails = fixed_invocation(&owner, &fixed, head_key, identity, b"nope");
    submit(&mut owner, head_key, read);
    let failed = submit(&mut owner, head_key, precondition_fails);
    owner.tick_once().expect("the pass runs");
    let Some(EchoOperationActionOutcomeV1::Obstructed(obstruction)) =
        owner.echo_operation_action_outcome_v1(&failed)
    else {
        panic!("a language-class result");
    };
    assert_eq!(
        obstruction.kind(),
        warp_core::EchoOperationObstructionKindV1::PreconditionMismatch
    );
    let wal = owner.runtime_wal().unwrap();
    wal.recover_read_only()
        .unwrap()
        .validate_echo_operation_parent_states_for_test(owner.runtime(), owner.provenance())
        .expect("the untampered log recovers");
    for installed_operation in [false, true] {
        let mut tampered = wal.recover_read_only().unwrap();
        tampered.change_echo_operation_action_fixed_evidence_identity_for_test(
            failed,
            installed_operation,
        );
        let error = tampered
            .validate_echo_operation_parent_states_for_test(owner.runtime(), owner.provenance())
            .expect_err("a changed FE identity is refused");
        assert!(
            error
                .to_string()
                .contains("obstruction evidence disagrees with reconstructed evaluation"),
            "the FE binding refuses it (installed operation: {installed_operation}): {error}"
        );
    }
}
