// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>
//! flyingrobots/echo#1279 review: units that hold an effect beside other
//! members, written by the real Tick to a filesystem WAL and reopened in a
//! fresh host. Each record here is one the writer produces for a lawful
//! unit; recovery must accept it, and must refuse the forgeries beside it.
//!
//! The members: the profiled link effect, and a fixed compare-and-set on
//! `DOC`'s `document` atom in the same warp. The link's keys write that
//! whole warp, so the two always interfere (C021 rule 2). Ingress identities
//! are content hashes, so a test that needs one member first varies the
//! other's bytes until it sorts after.

use super::*;
use crate::echo_operation::{
    inject_fixed_invariant_for_test, inject_footprint_mismatch_for_test,
    inspect_action_invocation_v1,
};

/// The node the fixed compare-and-set writes.
const DOC: NodeId = NodeId([0x67; 32]);
const FIXED_COORDINATE: &str = "echo.fixture.EffectWal.CompareAndSet.v1";

fn document() -> TypeId {
    crate::make_type_id("document")
}

fn doc() -> NodeKey {
    NodeKey {
        warp_id: ROOT_WARP,
        local_id: DOC,
    }
}

fn wal_dir() -> super::wal_recovery::WalDir {
    super::wal_recovery::wal_dir("mixed")
}

/// The link fixture's state, with `DOC` holding the `document` atom `hello`.
fn mixed_state() -> WorldlineState {
    let mut store = state().store(&ROOT_WARP).expect("root store").clone();
    store.insert_node(DOC, NodeRecord { ty: NODE_TYPE });
    store.set_node_attachment(
        DOC,
        Some(crate::AttachmentValue::Atom(crate::AtomPayload::new(
            document(),
            bytes::Bytes::from_static(b"hello"),
        ))),
    );
    WorldlineState::from_root_store(store, ROOT).expect("root state")
}

/// A host on [`mixed_state`] with the link and the fixed compare-and-set
/// installed. With `install` unset, nothing is installed: the fresh host
/// that reopens the WAL.
fn mixed_host(
    dir: &std::path::Path,
    install: bool,
) -> (
    TrustedRuntimeHost,
    WriterHeadKey,
    Option<(InstalledEchoOperation, InstalledEchoOperation)>,
) {
    let (mut host, head) = try_bare_host_on(
        Some(TrustedRuntimeWalConfig::filesystem(dir)),
        mixed_state(),
    )
    .expect("the WAL opens");
    if !install {
        return (host, head, None);
    }
    let link = install_link_package(
        &mut host,
        whole_warp_link_under(authority()),
        authority(),
        budget(),
    );
    let fixed = install_fixed(&mut host, authority(), budget());
    (host, head, Some((link, fixed)))
}

/// Installs the fixed compare-and-set package under `authority`.
fn install_fixed(
    host: &mut TrustedRuntimeHost,
    authority: Hash,
    budget: EchoOperationBudgetV1,
) -> InstalledEchoOperation {
    install_anchored(
        host,
        FIXED_COORDINATE,
        crate::echo_operation_target_profile_identity_v1(),
        crate::EchoOperationProgram::anchored_node_attachment_compare_and_set(
            NODE_TYPE,
            document(),
            1_024,
        ),
        authority,
        budget,
    )
}

/// Installs a fixed operation of `program` at `coordinate` under `authority`.
fn install_anchored(
    host: &mut TrustedRuntimeHost,
    coordinate: &str,
    profile: Hash,
    program: crate::EchoOperationProgram,
    authority: Hash,
    budget: EchoOperationBudgetV1,
) -> InstalledEchoOperation {
    let package = crate::ExecutableOperationPackage::new(
        coordinate,
        "echo.fixture.EffectWal.Obstruction/v1",
        crate::EchoOperationSemanticClosure::new(
            [0x71; 32],
            [0x72; 32],
            [0x73; 32],
            [0x74; 32],
            "echo.fixture.EffectWalSchema.v1",
            [0x75; 32],
            "echo.fixture.EffectWalLawpack.v1",
            [0x76; 32],
        ),
        profile,
        authority,
        budget,
        program,
    )
    .to_canonical_bytes()
    .expect("the fixed package encodes");
    let admitted = host
        .admit_echo_operation_package(
            &EchoOperationAdmissionPolicy::exact(
                crate::echo_operation_package_id_v1(&package).as_hash(),
                coordinate,
                authority,
                budget,
            ),
            package,
        )
        .expect("the fixed package is admitted");
    host.install_admitted_echo_operation_package(admitted)
        .expect("the fixed package installs")
}

/// A fixed compare-and-set of `DOC`'s `hello` to `replacement`, on the
/// host's current parent.
fn fixed_invocation(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    fixed: &InstalledEchoOperation,
    replacement: &[u8],
) -> Vec<u8> {
    fixed_invocation_with(host, head, fixed, GRANT, b"hello", replacement)
}

/// A fixed compare-and-set of `DOC` expecting `expected`, under `grant`,
/// on the host's current parent. `DOC` holds `hello`, so any other
/// `expected` fails the precondition.
fn fixed_invocation_with(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    fixed: &InstalledEchoOperation,
    grant: Hash,
    expected: &[u8],
    replacement: &[u8],
) -> Vec<u8> {
    let basis = host
        .echo_operation_evaluation_basis_v1(
            head,
            crate::echo_operation_anchored_node_application_basis_v1(doc(), document(), b"hello"),
        )
        .expect("basis");
    crate::EchoOperationInvocation::anchored_node_attachment_compare_and_set(
        fixed.package_id(),
        fixed.operation_coordinate(),
        basis,
        grant,
        EchoOperationBudgetV1::new(16, 4_096, 4_096),
        doc(),
        crate::echo_operation_atom_value_digest_v1(document(), expected),
        replacement.to_vec(),
    )
    .to_canonical_bytes()
    .expect("the fixed invocation encodes")
}

fn ingress(head: WriterHeadKey, bytes: &[u8]) -> Hash {
    echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes.to_vec())
        .unwrap()
        .ingress_id()
}

fn invocation_id(bytes: &[u8]) -> Hash {
    inspect_action_invocation_v1(bytes)
        .expect("an Action invocation")
        .invocation_id
        .as_hash()
}

fn durable(host: &mut TrustedRuntimeHost, head: WriterHeadKey, bytes: Vec<u8>) -> Hash {
    let envelope =
        echo_operation_action_envelope_v1(IngressTarget::ExactHead { key: head }, bytes).unwrap();
    host.app()
        .submit_intent_with_runtime_wal_ack(envelope)
        .expect("durably submitted")
        .submission_id
}

/// A fixed invocation that sorts after `first` in ingress order.
fn fixed_after(
    host: &TrustedRuntimeHost,
    head: WriterHeadKey,
    fixed: &InstalledEchoOperation,
    first: &[u8],
) -> Vec<u8> {
    let first = ingress(head, first);
    (0_u8..=255)
        .map(|byte| fixed_invocation(host, head, fixed, &[b'w', byte]))
        .find(|bytes| ingress(head, bytes) > first)
        .expect("some replacement sorts after the effect")
}

/// Codex P1 (blockers): a selected effect before an interfering fixed
/// Action in one committing Tick blocks it; the fixed Action is recorded
/// `RejectedFootprintConflict` with the effect as its blocker. A fresh host
/// reopens that WAL and recovers both outcomes.
#[test]
fn a_fixed_action_blocked_by_an_effect_recovers() {
    let dir = wal_dir();
    let (effect, conflict, outcomes) = {
        let (mut host, head, installed) = mixed_host(dir.path(), true);
        let (link, fixed) = installed.unwrap();
        let effect_bytes = invocation_with_steps(&host, head, &link, 16_384);
        let fixed_bytes = fixed_after(&host, head, &fixed, &effect_bytes);
        let effect = durable(&mut host, head, effect_bytes);
        let conflict = durable(&mut host, head, fixed_bytes);
        host.tick_once().expect("the Tick runs");
        assert!(matches!(
            effect_outcome(&host, &effect).arm(),
            EchoOperationEffectArmV1::Committed { .. }
        ));
        let Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(rejected)) =
            host.echo_operation_action_outcome_v1(&conflict).cloned()
        else {
            panic!("the fixed Action is blocked");
        };
        assert_eq!(
            rejected.blocked_by,
            vec![0],
            "blocked by the effect's entry"
        );
        let outcomes = (
            host.echo_operation_action_outcome_v1(&effect).cloned(),
            host.echo_operation_action_outcome_v1(&conflict).cloned(),
        );
        (effect, conflict, outcomes)
    };
    let (fresh, _, _) = mixed_host(dir.path(), false);
    assert_eq!(
        (
            fresh.echo_operation_action_outcome_v1(&effect).cloned(),
            fresh.echo_operation_action_outcome_v1(&conflict).cloned(),
        ),
        outcomes
    );
}

/// The abort record of a unit holding a fixed violator and an effect, and
/// the host that wrote it. With `violated_effect`, the effect is a violator
/// too.
fn fixed_violator_abort(
    dir: &std::path::Path,
    violated_effect: bool,
) -> (
    TrustedRuntimeHost,
    WriterHeadKey,
    InstalledEchoOperation,
    Hash,
    Hash,
) {
    let (mut host, head, installed) = mixed_host(dir, true);
    let (link, fixed) = installed.unwrap();
    let effect_bytes = invocation_with_steps(&host, head, &link, 16_384);
    let fixed_bytes = fixed_invocation(&host, head, &fixed, b"world");
    inject_fixed_invariant_for_test(invocation_id(&fixed_bytes));
    if violated_effect {
        inject_footprint_mismatch_for_test(invocation_id(&effect_bytes));
    }
    let effect = durable(&mut host, head, effect_bytes);
    let violator = durable(&mut host, head, fixed_bytes);
    host.tick_once().expect("the Tick runs");
    assert!(
        matches!(
            host.echo_operation_action_outcome_v1(&violator).cloned(),
            Some(EchoOperationActionOutcomeV1::Violated(_))
        ),
        "the fixed violator is terminal"
    );
    (host, head, link, effect, violator)
}

/// Codex P1 (fixed violator): a unit holding an effect and a fixed
/// violator, with no bounded read, aborts (C021 rule 7); the effect stays
/// pending (tag 130). A fresh host reopens that abort record.
#[test]
fn an_effect_unit_aborted_by_a_fixed_violator_recovers() {
    let dir = wal_dir();
    let (effect, violator, outcome) = {
        let (host, _, _, effect, violator) = fixed_violator_abort(dir.path(), false);
        assert!(host.echo_operation_action_outcome_v1(&effect).is_none());
        (
            effect,
            violator,
            host.echo_operation_action_outcome_v1(&violator).cloned(),
        )
    };
    let (mut fresh, _, _) = mixed_host(dir.path(), false);
    assert_eq!(
        fresh.echo_operation_action_outcome_v1(&violator).cloned(),
        outcome
    );
    assert!(fresh.echo_operation_action_outcome_v1(&effect).is_none());
    // CodeRabbit (#1279): the restored effect is pending, not dropped. The
    // abort did not advance the parent, so the next Tick commits it once.
    fresh.tick_once().expect("the Tick runs");
    assert!(matches!(
        effect_outcome(&fresh, &effect).arm(),
        EchoOperationEffectArmV1::Committed { .. }
    ));
}

/// Codex P2 and CodeRabbit (pending violator): in an abort a fixed
/// violator keeps, a violated effect rewritten as a pending tag 130 peer
/// with its completed output is refused. A violation is terminal under an
/// abort (`abort::effect_under_abort`).
#[test]
fn a_violated_effect_rewritten_as_pending_is_refused() {
    let dir = wal_dir();
    let (host, head, link, effect, _) = fixed_violator_abort(dir.path(), true);
    let output = oracle_output(&host, head, &link);
    let recovery = host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("recovers");
    recovery
        .validate_action_attempts_for_test(&host)
        .expect("the untouched abort record is accepted");
    let mut forged = recovery;
    let mut rewritten = 0;
    for attempt in &mut forged.action_attempts {
        for member in &mut attempt.record.members {
            if member.submission_id != effect {
                continue;
            }
            let crate::echo_operation::AttemptArmV1::Terminal {
                arm: crate::echo_operation::TerminalArmV1::Effect(result),
                ..
            } = &member.arm
            else {
                panic!("the violated effect is terminal: {:?}", member.arm);
            };
            assert!(matches!(
                result.arm(),
                EchoOperationEffectArmV1::Violated(_)
            ));
            member.arm = crate::echo_operation::AttemptArmV1::Pending(
                crate::echo_operation::action_record::PendingArmV1::AbortedEffect {
                    invocation_id: result.invocation_id(),
                    admission: result.admission,
                    output: output.clone(),
                },
            );
            rewritten += 1;
        }
    }
    assert_eq!(rewritten, 1);
    let error = forged
        .validate_action_attempts_for_test(&host)
        .expect_err("a violation recorded as pending is refused");
    assert!(error.to_string().contains("pending effect"), "{error}");
}

/// Two link effects of one input on one parent: the first in ingress
/// order is selected, the second deferred behind its keys (D3). With the
/// fault on both, the selected one violates, so the unit aborts, and the
/// deferred effect is recorded as a key deferral (tag 0 cause 4).
#[test]
fn a_key_deferred_effect_in_an_abort_recovers() {
    let dir = wal_dir();
    let (ids, outcomes) = {
        let (mut host, head, installed) =
            host_on(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
        let mut ids = Vec::new();
        for steps in [16_384, 16_383] {
            let bytes = invocation_with_steps(&host, head, &installed, steps);
            inject_footprint_mismatch_for_test(invocation_id(&bytes));
            ids.push(durable(&mut host, head, bytes));
        }
        host.tick_once().expect("the Tick runs");
        let record = host
            .runtime_wal()
            .expect("the WAL")
            .recover_read_only()
            .expect("recovers")
            .action_attempts;
        let [attempt] = &record[..] else {
            panic!("one abort record");
        };
        assert!(
            attempt.record.members.iter().any(|member| matches!(
                member.arm,
                crate::echo_operation::AttemptArmV1::NoArm(
                    crate::echo_operation::action_record::NO_ARM_KEY_DEFERRAL
                )
            )),
            "the deferred effect is a key deferral: {:?}",
            attempt.record.members
        );
        let outcomes = ids
            .iter()
            .map(|id| host.echo_operation_action_outcome_v1(id).cloned())
            .collect::<Vec<_>>();
        assert_eq!(
            outcomes.iter().filter(|outcome| outcome.is_some()).count(),
            1
        );
        (ids, outcomes)
    };
    let (fresh, _) = reopen_link(dir.path());
    assert_eq!(
        ids.iter()
            .map(|id| fresh.echo_operation_action_outcome_v1(id).cloned())
            .collect::<Vec<_>>(),
        outcomes
    );
}

fn reopen_link(dir: &std::path::Path) -> (TrustedRuntimeHost, WriterHeadKey) {
    bare_host(Some(TrustedRuntimeWalConfig::filesystem(dir)))
}

/// Codex and CodeRabbit P2 (stale charge): two effects of one input on one
/// parent; the first commits and the second, deferred, is stale at the next
/// Tick. A third effect on the new parent violates there, so that unit
/// aborts and keeps the stale refusal terminal with no units and the
/// invocation's tariff. A fresh host reopens it; a record whose stale
/// charge differs is refused.
#[test]
fn a_stale_effect_in_an_abort_keeps_its_exact_charge() {
    let dir = wal_dir();
    let (mut host, head, installed) =
        host_on(Some(TrustedRuntimeWalConfig::filesystem(dir.path())));
    let members = [16_384, 16_383].map(|steps| {
        let bytes = invocation_with_steps(&host, head, &installed, steps);
        (durable(&mut host, head, bytes.clone()), bytes)
    });
    host.tick_once().expect("the first Tick");
    let (stale, stale_bytes) = members
        .iter()
        .find(|(id, _)| host.echo_operation_action_outcome_v1(id).is_none())
        .cloned()
        .expect("one effect is deferred");
    // The violator sorts before the stale effect, so its keys are an
    // earlier holding the stale effect interferes with.
    let violator = (1_i128..=16_382)
        .rev()
        .map(|steps| invocation_with_steps(&host, head, &installed, steps))
        .find(|bytes| ingress(head, bytes) < ingress(head, &stale_bytes))
        .expect("some step budget sorts first");
    inject_footprint_mismatch_for_test(invocation_id(&violator));
    durable(&mut host, head, violator);
    host.tick_once().expect("the second Tick");
    let outcome = effect_outcome(&host, &stale);
    assert!(matches!(
        outcome.arm(),
        EchoOperationEffectArmV1::RefusedStale { .. }
    ));
    // The writer's stale charge, before it is used as the reference: no
    // units, at the invocation's tariff.
    assert_eq!(outcome.charge().units(), Some(0));
    assert_eq!(outcome.charge().tariff(), TARIFF);
    let recovery = host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("recovers");
    recovery
        .validate_action_attempts_for_test(&host)
        .expect("the untouched abort record is accepted");
    let forgeries: [fn(&mut crate::EchoOperationEffectResultV1); 2] = [
        |result| result.charge.units = result.charge.units.map(|n| n + 1),
        |result| result.charge.tariff = "ambyte-tariff/2".to_owned(),
    ];
    for forge in forgeries {
        let mut forged = recovery.clone();
        for attempt in &mut forged.action_attempts {
            for member in &mut attempt.record.members {
                if let crate::echo_operation::AttemptArmV1::Terminal {
                    arm: crate::echo_operation::TerminalArmV1::Effect(result),
                    ..
                } = &mut member.arm
                {
                    if member.submission_id == stale {
                        forge(result);
                    }
                }
            }
        }
        assert!(
            forged.validate_action_attempts_for_test(&host).is_err(),
            "a stale effect's forged charge is refused"
        );
    }
    // Codex (freshness, cause 4): the stale refusal rewritten as a key
    // deferral is refused. The writer refuses a stale effect before
    // selection, so it is never deferred.
    let mut forged = recovery.clone();
    for attempt in &mut forged.action_attempts {
        let violator_first = attempt
            .record
            .members
            .first()
            .is_some_and(|member| member.submission_id != stale);
        assert!(
            violator_first,
            "the violator precedes the stale effect, so it supplies interfering keys"
        );
        for member in &mut attempt.record.members {
            if member.submission_id == stale {
                member.arm = crate::echo_operation::AttemptArmV1::NoArm(
                    crate::echo_operation::action_record::NO_ARM_KEY_DEFERRAL,
                );
            }
        }
    }
    assert!(
        forged.validate_action_attempts_for_test(&host).is_err(),
        "a stale effect recorded as deferred is refused"
    );
    // Codex (freshness): the stale refusal rewritten as a pending tag 130
    // peer, with the output its evaluation would give at the newer parent,
    // is refused. The writer compares the basis before evaluating.
    let output = oracle_output(&host, head, &installed);
    let mut forged = recovery;
    let mut rewritten = 0;
    for attempt in &mut forged.action_attempts {
        for member in &mut attempt.record.members {
            if member.submission_id != stale {
                continue;
            }
            let crate::echo_operation::AttemptArmV1::Terminal {
                arm: crate::echo_operation::TerminalArmV1::Effect(result),
                ..
            } = &member.arm
            else {
                panic!("the stale effect is terminal");
            };
            member.arm = crate::echo_operation::AttemptArmV1::Pending(
                crate::echo_operation::action_record::PendingArmV1::AbortedEffect {
                    invocation_id: result.invocation_id(),
                    admission: result.admission,
                    output: output.clone(),
                },
            );
            rewritten += 1;
        }
    }
    assert_eq!(rewritten, 1);
    let error = forged
        .validate_action_attempts_for_test(&host)
        .expect_err("a stale effect recorded as pending is refused");
    assert!(error.to_string().contains("pending effect"), "{error}");
    drop(host);
    let (fresh, _) = reopen_link(dir.path());
    assert_eq!(effect_outcome(&fresh, &stale), outcome);
}

const READ_PACKAGE: &str =
    include_str!("../../../tests/fixtures/ambyte-node-atom-read/executable-operation-package.hex");
const READ_COORDINATE: &str = "jedit.text.replace_range@1.replaceRange";
const READ_TARGET: &str = "2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04";

/// The authority profile the retained bounded-read package names.
fn read_authority() -> Hash {
    hash(
        b"echo:operation-profile:v1\0",
        b"echo.operation.authority.explicit-read-view/v1",
    )
}

/// Grant A′ of ruling C009 Table 61: `ReadAtoms` over the whole worldline.
fn read_grant(head: WriterHeadKey) -> crate::EchoBoundedReadGrantV1 {
    crate::EchoBoundedReadGrantV1::new(
        vec![crate::EchoBoundedReadCapabilityV1::ReadAtoms],
        vec![crate::EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: head.worldline_id,
        }],
    )
    .expect("grant A′ is valid")
}

/// A host on [`mixed_state`] with the link and the retained bounded-read
/// package installed under the read package's authority, and one Action
/// policy naming grant A′ for both.
fn read_host(dir: &std::path::Path) -> (TrustedRuntimeHost, WriterHeadKey, InstalledEchoOperation) {
    read_host_on(dir, mixed_state())
}

/// As [`read_host`], on `state`.
fn read_host_on(
    dir: &std::path::Path,
    state: WorldlineState,
) -> (TrustedRuntimeHost, WriterHeadKey, InstalledEchoOperation) {
    let (mut host, head) = try_bare_host_on(Some(TrustedRuntimeWalConfig::filesystem(dir)), state)
        .expect("the WAL opens");
    let open = EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX);
    let link = install_link(&mut host, read_authority(), open);
    let package = hex::decode(READ_PACKAGE.trim()).expect("fixture hex");
    let policy = EchoOperationAdmissionPolicy::exact(
        hash(b"echo:operation-package:v1\0", &package),
        READ_COORDINATE,
        read_authority(),
        open,
    )
    .with_bounded_read_host_policy(
        crate::EchoOperationBoundedReadHostPolicyV1::new(
            [hex::decode(READ_TARGET)
                .unwrap()
                .try_into()
                .expect("32 bytes")],
            crate::EchoOperationBoundedReadCeilingsV1::new(
                u64::MAX,
                u64::MAX,
                u64::MAX,
                u64::MAX,
                u64::MAX,
            ),
        )
        .expect("one target"),
    );
    let admitted = host
        .admit_echo_operation_package(&policy, package)
        .expect("the bounded-read package is admitted");
    host.install_admitted_echo_operation_package(admitted)
        .expect("the bounded-read package installs");
    let grant = read_grant(head);
    host.install_bounded_read_admission_v1(
        EchoOperationInvocationAdmissionPolicy::new(read_authority(), grant.identity(), open),
        grant,
    )
    .expect("the policy and grant agree");
    (host, head, link)
}

/// A bounded read of `DOC`'s `document` atom expecting `nope`: the atom
/// holds `hello`, so the read fails (an Ambyte failure, tag 7).
fn failing_read(host: &TrustedRuntimeHost, head: WriterHeadKey) -> Vec<u8> {
    read_expecting(host, head, b"nope")
}

/// A bounded read of `DOC`'s `document` atom expecting `expected`, on the
/// head's current basis, naming grant A′.
fn read_expecting(host: &TrustedRuntimeHost, head: WriterHeadKey, expected: &[u8]) -> Vec<u8> {
    let package = hex::decode(READ_PACKAGE.trim()).expect("fixture hex");
    let input = encode_canonical_cbor_v1(&map(vec![
        (
            "address",
            map(vec![
                ("nodeId", id(DOC.0)),
                ("typeId", id(document().0)),
                ("warpId", id(ROOT_WARP.0)),
            ]),
        ),
        ("expected", Value::Bytes(expected.to_vec())),
    ]))
    .unwrap();
    let schema = hash(
        b"echo:operation-profile:v1\0",
        b"echo.operation.basis.compiler-produced-bounded-read/v1",
    );
    let basis = host
        .echo_operation_evaluation_basis_v1(
            head,
            EchoOperationApplicationBasisV1::new(schema, DOC.0),
        )
        .expect("basis");
    let tick = basis
        .commit_global_tick()
        .map_or(Value::Null, |tick| Value::Integer(tick.as_u64().into()));
    encode_canonical_cbor_v1(&map(vec![
        ("kind", t("compiler-produced-bounded-read/v1")),
        ("schema", t("echo.operation-invocation/v1")),
        (
            "package_id",
            id(hash(b"echo:operation-package:v1\0", &package)),
        ),
        (
            "read_aperture",
            Value::Array(vec![map(vec![
                ("node_id", id(DOC.0)),
                ("warp_id", id(ROOT_WARP.0)),
            ])]),
        ),
        (
            "semantic_budget",
            map(vec![
                ("units", Value::Integer(1_048_584)),
                ("tariff", t("ambyte-tariff/2")),
            ]),
        ),
        (
            "delegated_budget",
            map(vec![
                ("steps", Value::Integer(1_048_576)),
                ("read_bytes", Value::Integer(1_048_576)),
                ("write_bytes", Value::Integer(0)),
            ]),
        ),
        (
            "evaluation_basis",
            map(vec![
                ("head_id", id(head.head_id.as_bytes())),
                ("commit_id", id(basis.commit_id())),
                ("state_root", id(basis.state_root())),
                ("worldline_id", id(head.worldline_id.as_bytes())),
                (
                    "worldline_tick",
                    Value::Integer(basis.worldline_tick().as_u64().into()),
                ),
                ("commit_global_tick", tick),
                ("application_basis_value_identity", id(DOC.0)),
                ("application_basis_schema_identity", id(schema)),
            ]),
        ),
        ("operation_coordinate", t(READ_COORDINATE)),
        ("application_input_bytes", Value::Bytes(input)),
        ("authority_grant_identity", id(read_grant(head).identity())),
    ]))
    .unwrap()
}

/// `bytes` with its authority grant identity replaced by `identity`.
fn naming(bytes: &[u8], identity: Hash) -> Vec<u8> {
    let Value::Map(mut fields) = decode_canonical_cbor_v1(bytes).expect("canonical") else {
        panic!("an invocation is a map");
    };
    for (key, value) in &mut fields {
        if *key == t("authority_grant_identity") {
            *value = id(identity);
        }
    }
    encode_canonical_cbor_v1(&Value::Map(fields)).unwrap()
}

/// C009 installation witness, case 4 ("Revocation is not provided"): a
/// read admitted under grant A′ keeps A′ when policy B with grant B
/// replaces the pair before the read is evaluated. B is A′ without
/// `ReadAtoms`, so evaluation under B would be the violation
/// `CapabilityNotGranted(ReadAtoms)`, and re-admission under policy B would
/// refuse the read's grant identity as `AuthorityGrantMismatch`; under A′
/// it commits.
///
/// A public pass admits and evaluates in one step, and any commit between
/// the two would make the read's exact basis stale, so the test runs the
/// host's own admission step alone, then the replacement, then the Tick.
#[test]
fn replacement_after_admission_keeps_the_admitted_grant() {
    let dir = wal_dir();
    let (mut host, head, _link) = read_host(dir.path());
    let a = read_grant(head);
    let read = read_expecting(&host, head, b"hello");
    let submission = durable(&mut host, head, read);
    let mut staging = crate::coordinator::TicketedIngressStagingRollback::default();
    let admitted = host
        .admit_pending_echo_operation_actions_v1(&mut staging)
        .expect("the admission step runs");
    assert_eq!(
        admitted
            .get(&submission)
            .and_then(AdmittedEchoOperationInvocation::bounded_read_grant_bytes),
        Some(a.to_canonical_bytes()),
        "the admitted evidence retains grant A′'s canonical bytes"
    );
    let basis = host
        .echo_operation_evaluation_basis_v1(
            head,
            EchoOperationApplicationBasisV1::new(
                hash(
                    b"echo:operation-profile:v1\0",
                    b"echo.operation.basis.compiler-produced-bounded-read/v1",
                ),
                DOC.0,
            ),
        )
        .expect("basis");
    let b = crate::EchoBoundedReadGrantV1::new(
        Vec::new(),
        vec![crate::EchoBoundedReadAuthorizationV1::WholeWorldline {
            worldline_id: head.worldline_id,
        }],
    )
    .expect("grant B is valid");
    assert_ne!(b.identity(), a.identity());
    host.install_bounded_read_admission_v1(
        EchoOperationInvocationAdmissionPolicy::new(
            read_authority(),
            b.identity(),
            EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
        ),
        b,
    )
    .expect("policy B names grant B");
    let unchanged = host
        .echo_operation_evaluation_basis_v1(
            head,
            EchoOperationApplicationBasisV1::new(
                hash(
                    b"echo:operation-profile:v1\0",
                    b"echo.operation.basis.compiler-produced-bounded-read/v1",
                ),
                DOC.0,
            ),
        )
        .expect("basis");
    assert_eq!(
        unchanged.commit_id(),
        basis.commit_id(),
        "nothing committed between admission and evaluation"
    );
    host.tick_once().expect("the Tick runs");
    let outcome = host.echo_operation_action_outcome_v1(&submission);
    assert!(
        matches!(outcome, Some(EchoOperationActionOutcomeV1::Committed(_))),
        "the read evaluates under grant A′ and commits: {outcome:?}"
    );
    assert_eq!(
        host.echo_operation_action_admission_obstruction_v1(&submission),
        None,
        "the admitted read is not re-admitted under policy B"
    );
}

/// Codex P1 (no-commit attempt): a failed bounded read beside an effect
/// refused outside its keys makes no commit and does not abort (C016 N6-b);
/// the refusal is terminal in that attempt record, as settlement decided
/// it. A fresh host reopens the record and recovers the refusal; a record
/// whose refusal arm or charge differs from its re-derivation is refused.
#[test]
fn an_effect_refusal_in_a_no_commit_attempt_recovers() {
    let dir = wal_dir();
    let (mut host, head, link) = read_host(dir.path());
    let read = failing_read(&host, head);
    let effect_bytes = naming(
        &invocation_with_steps(&host, head, &link, 16_384),
        read_grant(head).identity(),
    );
    crate::echo_operation::inject_outside_keys_for_test(invocation_id(&effect_bytes));
    let read = durable(&mut host, head, read);
    let effect = durable(&mut host, head, effect_bytes);
    host.tick_once().expect("the Tick runs");
    let outcome = effect_outcome(&host, &effect);
    assert!(
        matches!(
            outcome.arm(),
            EchoOperationEffectArmV1::RefusedOutsideKeys { .. }
        ),
        "{outcome:?}"
    );
    let read_outcome = host.echo_operation_action_outcome_v1(&read).cloned();
    assert!(
        matches!(
            read_outcome,
            Some(EchoOperationActionOutcomeV1::BoundedRead(_))
        ),
        "{read_outcome:?}"
    );
    let recovery = host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("recovers");
    let [attempt] = &recovery.action_attempts[..] else {
        panic!("one attempt record");
    };
    assert!(!attempt.record.aborts(), "the unit does not abort");
    recovery
        .validate_action_attempts_for_test(&host)
        .expect("the untouched attempt record is accepted");
    let forgeries: [fn(&mut crate::EchoOperationEffectResultV1); 3] = [
        |result| result.charge.units = result.charge.units.map(|n| n + 1),
        |result| {
            result.arm = EchoOperationEffectArmV1::RefusedOutsideKeys {
                detail: "forged".to_owned(),
            }
        },
        |result| result.arm = EchoOperationEffectArmV1::PackageChanged,
    ];
    for forge in forgeries {
        let mut forged = recovery.clone();
        for attempt in &mut forged.action_attempts {
            for member in &mut attempt.record.members {
                if let crate::echo_operation::AttemptArmV1::Terminal {
                    arm: crate::echo_operation::TerminalArmV1::Effect(result),
                    ..
                } = &mut member.arm
                {
                    forge(result);
                }
            }
        }
        assert!(
            forged.validate_action_attempts_for_test(&host).is_err(),
            "a forged effect refusal is refused"
        );
    }
    drop(host);
    let (fresh, _) = try_bare_host_on(
        Some(TrustedRuntimeWalConfig::filesystem(dir.path())),
        mixed_state(),
    )
    .expect("the WAL reopens");
    assert_eq!(effect_outcome(&fresh, &effect), outcome);
    assert_eq!(
        fresh.echo_operation_action_outcome_v1(&read).cloned(),
        read_outcome
    );
}

/// Codex P2 (cause 4): in an abort a fixed violator keeps, a violated effect
/// rewritten as a key deferral (tag 0, cause 4) is refused. No earlier
/// member holds keys it interferes with, so the writer evaluated it.
#[test]
fn an_undeferred_effect_rewritten_as_a_key_deferral_is_refused() {
    let dir = wal_dir();
    let (host, _, _, effect, _) = fixed_violator_abort(dir.path(), true);
    let mut forged = host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("recovers");
    let mut rewritten = 0;
    for attempt in &mut forged.action_attempts {
        for member in &mut attempt.record.members {
            if member.submission_id == effect {
                member.arm = crate::echo_operation::AttemptArmV1::NoArm(
                    crate::echo_operation::action_record::NO_ARM_KEY_DEFERRAL,
                );
                rewritten += 1;
            }
        }
    }
    assert_eq!(rewritten, 1);
    assert!(
        forged.validate_action_attempts_for_test(&host).is_err(),
        "an evaluated effect recorded as deferred is refused"
    );
}

/// Codex P2 (freshness, no-commit attempt): effects A and B of one input
/// name genesis; A commits and B is deferred. At the next Tick a failed
/// bounded read, B (now stale) and C (B's input on the new parent, refused
/// outside its keys) make no commit and do not abort. The record recovers
/// as written; B's stale refusal rewritten as C's evaluated refusal, which
/// is what evaluating B at the new parent gives, is refused.
#[test]
fn a_stale_effect_rewritten_as_evaluated_in_a_no_commit_attempt_is_refused() {
    let dir = wal_dir();
    let (mut host, head, link) = read_host(dir.path());
    let grant = read_grant(head).identity();
    let ids = [16_384, 16_383].map(|steps| {
        let bytes = naming(&invocation_with_steps(&host, head, &link, steps), grant);
        durable(&mut host, head, bytes)
    });
    host.tick_once().expect("the first Tick");
    let stale = *ids
        .iter()
        .find(|id| host.echo_operation_action_outcome_v1(id).is_none())
        .expect("one effect is deferred");
    let read = failing_read(&host, head);
    let c_bytes = naming(&invocation_with_steps(&host, head, &link, 16_382), grant);
    crate::echo_operation::inject_outside_keys_for_test(invocation_id(&c_bytes));
    durable(&mut host, head, read);
    let c = durable(&mut host, head, c_bytes);
    host.tick_once().expect("the second Tick");
    assert!(matches!(
        effect_outcome(&host, &stale).arm(),
        EchoOperationEffectArmV1::RefusedStale { .. }
    ));
    let evaluated = effect_outcome(&host, &c);
    assert!(matches!(
        evaluated.arm(),
        EchoOperationEffectArmV1::RefusedOutsideKeys { .. }
    ));
    let recovery = host
        .runtime_wal()
        .expect("the WAL")
        .recover_read_only()
        .expect("recovers");
    let [attempt] = &recovery.action_attempts[..] else {
        panic!("one attempt record");
    };
    assert!(!attempt.record.aborts());
    recovery
        .validate_action_attempts_for_test(&host)
        .expect("the untouched attempt record is accepted");
    let written = [stale, c].map(|id| host.echo_operation_action_outcome_v1(&id).cloned());
    let mut forged = recovery;
    for attempt in &mut forged.action_attempts {
        for member in &mut attempt.record.members {
            if let crate::echo_operation::AttemptArmV1::Terminal {
                arm: crate::echo_operation::TerminalArmV1::Effect(result),
                ..
            } = &mut member.arm
            {
                if member.submission_id == stale {
                    result.arm = evaluated.arm().clone();
                    result.charge = evaluated.charge.clone();
                }
            }
        }
    }
    let error = forged
        .validate_action_attempts_for_test(&host)
        .expect_err("a stale effect recorded as evaluated is refused");
    assert!(error.to_string().contains("basis"), "{error}");
    // CodeRabbit (control): a fresh host reopens the untouched WAL and
    // restores both refusals as the writer published them.
    drop(host);
    let (fresh, _) = try_bare_host_on(
        Some(TrustedRuntimeWalConfig::filesystem(dir.path())),
        mixed_state(),
    )
    .expect("the WAL reopens");
    assert_eq!(
        [stale, c].map(|id| fresh.echo_operation_action_outcome_v1(&id).cloned()),
        written
    );
}

#[path = "wal_recovery_unit.rs"]
mod unit;

#[path = "recorded_refusals.rs"]
mod recorded_refusals;

/// Return the pending effect payload after a fixed peer aborts its unit.
pub(super) fn recovered_pending_output(
    build: impl FnOnce(&mut TrustedRuntimeHost, WriterHeadKey) -> Vec<u8>,
) -> Vec<u8> {
    let dir = wal_dir();
    let (mut host, head, _) = mixed_host(dir.path(), false);
    let fixed = install_fixed(&mut host, authority(), budget());
    let effect_bytes = build(&mut host, head);
    let fixed_bytes = fixed_invocation(&host, head, &fixed, b"world");
    inject_fixed_invariant_for_test(invocation_id(&fixed_bytes));
    let effect = durable(&mut host, head, effect_bytes);
    let violator = durable(&mut host, head, fixed_bytes);
    host.tick_once().expect("abort");
    assert!(matches!(
        host.echo_operation_action_outcome_v1(&violator),
        Some(EchoOperationActionOutcomeV1::Violated(_))
    ));
    assert!(host.echo_operation_action_outcome_v1(&effect).is_none());
    drop(host);

    let (fresh, _, _) = mixed_host(dir.path(), false);
    let recovery = fresh.runtime_wal().unwrap().recover_read_only().unwrap();
    recovery.validate_action_attempts_for_test(&fresh).unwrap();
    let [attempt] = &recovery.action_attempts[..] else {
        panic!("one attempted unit")
    };
    assert!(attempt.record.aborts());
    let member = attempt
        .record
        .members
        .iter()
        .find(|m| m.submission_id == effect)
        .unwrap();
    let crate::echo_operation::AttemptArmV1::Pending(
        crate::echo_operation::action_record::PendingArmV1::AbortedEffect { output, .. },
    ) = &member.arm
    else {
        panic!("expected tag 130")
    };
    output.clone()
}

#[test]
fn retry_edit_after_grant_replacement() {
    check_retry_edit(
        EchoOperationInvocationAdmissionPolicy::new(authority(), [0x62; 32], budget()),
        false,
    );
}

#[test]
fn retry_edit_after_binding_retirement() {
    check_retry_edit(
        EchoOperationInvocationAdmissionPolicy::new([0x61; 32], GRANT, budget()),
        false,
    );
}

#[test]
fn retry_edit_with_current_policy() {
    check_retry_edit(invocation_policy(), true);
}

fn check_retry_edit(policy: EchoOperationInvocationAdmissionPolicy, commits: bool) {
    let dir = wal_dir();
    let (mut host, head, installed) = mixed_host(dir.path(), true);
    let (link, fixed) = installed.unwrap();
    let basis = |host: &TrustedRuntimeHost| {
        host.echo_operation_evaluation_basis_v1(head, application_basis())
            .unwrap()
    };
    let before = basis(&host);
    let bytes = invocation_with_steps(&host, head, &link, 16_384);
    let edit = host
        .admit_echo_operation_invocation(&invocation_policy(), &bytes)
        .unwrap();
    let fixed_bytes = fixed_invocation(&host, head, &fixed, b"world");
    inject_fixed_invariant_for_test(invocation_id(&fixed_bytes));
    let violator = durable(&mut host, head, fixed_bytes);
    let id = host
        .dispatch_admitted_effect_v1(edit)
        .unwrap()
        .expect("edit dispatched");
    assert!(matches!(
        host.echo_operation_action_outcome_v1(&violator),
        Some(EchoOperationActionOutcomeV1::Violated(_))
    ));
    assert!(host.echo_operation_action_outcome_v1(&id).is_none());
    assert_eq!(basis(&host), before);

    host.install_echo_operation_action_admission_policy_v1(policy);
    host.tick_once().expect("retry");
    let after = basis(&host);
    if commits {
        assert!(matches!(
            effect_outcome(&host, &id).arm(),
            EchoOperationEffectArmV1::Committed { .. }
        ));
        assert_eq!(after.worldline_tick().as_u64(), 1);
    } else {
        assert!(
            host.echo_operation_action_outcome_v1(&id).is_none(),
            "retired edit disclosed an outcome"
        );
        assert!(host
            .echo_operation_action_admission_obstruction_v1(&id)
            .is_some());
        assert_eq!(after, before);
    }
    drop(host);
    let (mut fresh, _, _) = mixed_host(dir.path(), false);
    fresh.tick_once().expect("retry after recovery");
    assert_eq!(basis(&fresh), after);
    assert_eq!(
        fresh.echo_operation_action_outcome_v1(&id).is_some(),
        commits
    );
}
