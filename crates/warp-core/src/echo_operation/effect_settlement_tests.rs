// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Effect members in the one Action-batch authority (flyingrobots/echo#1258;
//! ruling C021 rules 7 and 8), at the settlement boundary:
//! `settle_action_batch_v1` over real fixed preparations and effect members
//! as the Tick's effect pass hands them over.
//!
//! The effect members are built here, not evaluated: E1's faulted result is
//! the `Violated(FootprintMismatch)` arm that the C021 rule 8 fault makes the
//! pass produce (`inject_footprint_mismatch_for_test`), a deferred effect is
//! `Deferred`, and a derived effect carries a hand-written one-operation
//! patch with its exact footprint. Five real link evaluations in one host
//! Tick cannot be put in the witness's ingress order, because ingress
//! identities are content hashes; the host-level fault is witnessed alone in
//! `trusted_runtime_host/effect_tick_tests.rs`.
//!
//! Expected values come from the ruling's text (one-admission-path.md,
//! "Mixed fixed and effect candidates (ruling C021)", rules 4, 7 and 8),
//! not from the code under test.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use super::effect_outcome::EchoOperationEffectDerivationKindV1 as Kind;
use super::fixed_characterization_tests::{
    compare_and_set_installation, compare_and_set_invocation, node, package_budget, prepare,
    state_with, writer_head, ATOM_TYPE,
};
use super::*;
use crate::edict_effects::DeclaredEffectKeys;

const TARIFF: &str = "ambyte-tariff/3";

/// Member labels, in the witness's ingress order.
const E1: u8 = 1;
const F1: u8 = 2;
const E2: u8 = 3;
const E3: u8 = 4;
const F2: u8 = 5;

fn invocation_of(label: u8) -> Hash {
    [0xe0 + label; 32]
}

/// The one-operation patch an effect writing `target`'s alpha atom derives,
/// and its exact footprint.
fn derived_write(target: NodeKey, value: &'static [u8]) -> (WarpTickPatchV1, Footprint) {
    let key = AttachmentKey::node_alpha(target);
    let patch = WarpTickPatchV1::new(
        crate::POLICY_ID_NO_POLICY_V0,
        [0x5e; 32],
        TickCommitStatus::Committed,
        vec![crate::SlotId::Attachment(key)],
        vec![crate::SlotId::Attachment(key)],
        vec![WarpOp::SetAttachment {
            key,
            value: Some(AttachmentValue::Atom(AtomPayload::new(
                crate::make_type_id(ATOM_TYPE),
                Bytes::from_static(value),
            ))),
        }],
    );
    let mut footprint = Footprint::default();
    footprint.a_write.insert(key);
    (patch, footprint)
}

/// An effect member whose keys are exactly the write of `target`'s alpha
/// atom, with what the effect pass produced for it.
fn effect(
    label: u8,
    state: &WorldlineState,
    target: NodeKey,
    result: EffectTickResultV1,
) -> SchedulerEchoOperationCandidateV1 {
    let (_, footprint) = derived_write(target, b"");
    let invocation_id = invocation_of(label);
    SchedulerEchoOperationCandidateV1 {
        submission_id: [label; 32],
        ingress_id: [label; 32],
        scope: bounded_read_commit::synthetic_scope(
            state.root().warp_id,
            EchoOperationInvocationIdV1(invocation_id),
        ),
        rule_id: [0x5e; 32],
        preparation: EchoOperationPreparationV1::Effect(Box::new(
            EchoOperationEffectPreparationV1 {
                keys: DeclaredEffectKeys::exact_of_footprint(&footprint),
                invocation_id,
                admission: crate::echo_operation::effect_outcome::EchoOperationEffectAdmissionV1 {
                    policy_id: [0x61; 32],
                    maximum_budget: EchoOperationBudgetV1 {
                        steps: 1,
                        read_bytes: 1,
                        write_bytes: 1,
                    },
                    admission_id: EchoOperationInvocationAdmissionIdV1::from_recorded([0x62; 32]),
                },
                tariff: TARIFF.to_owned(),
                result,
            },
        )),
    }
}

fn derived(target: NodeKey, label: u8) -> EffectTickResultV1 {
    let (patch, footprint) = derived_write(target, b"effect");
    EffectTickResultV1::Derived {
        patch,
        footprint,
        output: vec![0xa0 + label],
        units: 40 + u64::from(label),
    }
}

fn faulted() -> EffectTickResultV1 {
    EffectTickResultV1::Refused {
        arm: EchoOperationEffectArmV1::Violated(EchoOperationEffectDerivationRefusalV1 {
            kind: Kind::FootprintMismatch,
            detail: "injected fault: derived operations differ from their write set".to_owned(),
        }),
        units: Some(41),
        output: vec![0xa1],
    }
}

/// A compare-and-set of `target`'s `before` atom to `after`, prepared on
/// `state`.
fn fixed(label: u8, state: &WorldlineState, target: NodeKey) -> SchedulerEchoOperationCandidateV1 {
    let cas = compare_and_set_installation();
    let invocation =
        compare_and_set_invocation(&cas, state, target, b"before", b"after", package_budget());
    let preparation = prepare(&cas, &invocation, state, state);
    assert!(
        matches!(preparation, EchoOperationPreparationV1::Prepared(_)),
        "the fixed member prepares: {preparation:?}"
    );
    SchedulerEchoOperationCandidateV1 {
        submission_id: [label; 32],
        ingress_id: [label; 32],
        scope: target,
        rule_id: cas.installed_operation_id().as_hash(),
        preparation,
    }
}

/// The witness's nodes: `shared` (E1, F1 and E2 write it), `effect_only`
/// (E3) and `fixed_only` (F2), each holding the atom `before`.
struct Nodes {
    shared: NodeKey,
    effect_only: NodeKey,
    fixed_only: NodeKey,
}

fn nodes() -> Nodes {
    Nodes {
        shared: node("witness-shared"),
        effect_only: node("witness-effect-only"),
        fixed_only: node("witness-fixed-only"),
    }
}

/// The C021 rule 8 batch, E1 with or without its fault, in ingress order.
fn witness_batch(
    state: &WorldlineState,
    nodes: &Nodes,
    e1: EffectTickResultV1,
) -> Vec<SchedulerEchoOperationCandidateV1> {
    vec![
        effect(E1, state, nodes.shared, e1),
        fixed(F1, state, nodes.shared),
        // E2 interferes with E1's keys: the pass defers it, never evaluated.
        effect(E2, state, nodes.shared, EffectTickResultV1::Deferred),
        effect(E3, state, nodes.effect_only, derived(nodes.effect_only, E3)),
        fixed(F2, state, nodes.fixed_only),
    ]
}

fn settle(
    candidates: Vec<SchedulerEchoOperationCandidateV1>,
    state: &mut WorldlineState,
) -> EchoOperationActionBatchSettlementV1 {
    let state_root_before = state.state_root();
    settlement::settle_action_batch_v1(
        candidates,
        writer_head(),
        state,
        &mut crate::tick_patch::StateJournal::default(),
        state_root_before,
        GlobalTick::from_raw(1),
        crate::POLICY_ID_NO_POLICY_V0,
        false,
    )
    .expect("the unit settles without a runtime error")
}

fn atom_of(state: &WorldlineState, target: NodeKey) -> Option<Vec<u8>> {
    match state
        .store(&target.warp_id)?
        .node_attachment(&target.local_id)?
    {
        AttachmentValue::Atom(atom) => Some(atom.bytes.to_vec()),
        AttachmentValue::Descend(_) => None,
    }
}

/// C021 rule 8, faulted: E1's derivation reports `FootprintMismatch`, so
/// the unit settles nothing. E1 is terminal `Violated` (tag 12 sub-tag 7),
/// E2 is a key deferral (tag 0 cause 4), E3 is pending with its completed
/// output (tag 130), F1 and F2 would have committed (129/1), and no
/// `RejectedFootprintConflict` is recorded for F1.
#[test]
fn a_faulted_effect_aborts_the_mixed_unit_and_keeps_every_peer_pending() {
    let nodes = nodes();
    let mut state = state_with(&[nodes.shared, nodes.effect_only, nodes.fixed_only]);
    let root_before = state.state_root();
    let tick_before = state.current_tick();
    let batch = witness_batch(&state, &nodes, faulted());
    let EchoOperationActionBatchSettlementV1::NoCommit(decisions) = settle(batch, &mut state)
    else {
        panic!("a unit with a violating effect makes no commit");
    };
    assert_eq!(state.state_root(), root_before, "no patch settles");
    assert_eq!(
        state.current_tick(),
        tick_before,
        "the parent does not advance"
    );
    let labels = decisions
        .iter()
        .map(|(submission, _, _)| submission[0])
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        [E1, F1, E2, E3, F2],
        "every member, in ingress order"
    );
    for (submission, _, decision) in &decisions {
        match (submission[0], decision) {
            (E1, EchoOperationNoCommitDecisionV1::Effect(result)) => {
                assert_eq!(result.invocation_id, invocation_of(E1));
                assert!(
                    matches!(
                        &result.arm,
                        EchoOperationEffectArmV1::Violated(refusal)
                            if refusal.kind == Kind::FootprintMismatch
                                && refusal.detail.starts_with("injected fault")
                    ),
                    "E1 is refused terminally with its diagnostic: {result:?}"
                );
                assert_eq!(result.charge.tariff, TARIFF);
                assert!(!decision.is_pending());
            }
            (E2, EchoOperationNoCommitDecisionV1::KeyDeferral) => {
                assert!(decision.is_pending(), "E2 is pending and never evaluated");
            }
            (
                E3,
                EchoOperationNoCommitDecisionV1::Pending(
                    action_record::PendingArmV1::AbortedEffect {
                        invocation_id,
                        output,
                        ..
                    },
                ),
            ) => {
                assert_eq!(*invocation_id, invocation_of(E3));
                assert_eq!(output, &[0xa0 + E3], "E3 keeps its completed output");
                assert!(decision.is_pending());
            }
            (
                F1 | F2,
                EchoOperationNoCommitDecisionV1::Pending(
                    action_record::PendingArmV1::AbortedWouldCommit { .. },
                ),
            ) => assert!(decision.is_pending()),
            (label, other) => panic!("member {label} has the wrong arm: {other:?}"),
        }
    }
}

/// C021 rule 8, control: the same batch without the fault. E1 commits; F1
/// is terminal `RejectedFootprintConflict` blocked by E1's entry (rule 4,
/// `[E, F]`); E2 stays pending with no entry; E3 and F2 commit.
#[test]
fn without_the_fault_the_mixed_unit_commits_e1_e3_and_f2() {
    let nodes = nodes();
    let mut state = state_with(&[nodes.shared, nodes.effect_only, nodes.fixed_only]);
    let tick_before = state.current_tick();
    let batch = witness_batch(&state, &nodes, derived(nodes.shared, E1));
    let EchoOperationActionBatchSettlementV1::Commit(material) = settle(batch, &mut state) else {
        panic!("the control unit commits");
    };
    assert_eq!(state.current_tick().as_u64(), tick_before.as_u64() + 1);
    assert_eq!(material.pending, vec![[E2; 32]], "E2 stays pending");
    let outcome = |label: u8| {
        material
            .outcomes
            .iter()
            .find(|(submission, _)| *submission == [label; 32])
            .map(|(_, outcome)| outcome)
    };
    assert!(outcome(E2).is_none(), "a deferred effect has no outcome");
    for label in [E1, E3] {
        assert!(
            matches!(
                outcome(label),
                Some(EchoOperationActionOutcomeV1::Effect(result))
                    if matches!(result.arm, EchoOperationEffectArmV1::Committed { .. })
            ),
            "effect {label} commits: {:?}",
            outcome(label)
        );
    }
    assert!(matches!(
        outcome(F2),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
    let entries = material.tick_receipt.entries();
    let entry_of = |scope: NodeKey| {
        entries
            .iter()
            .position(|entry| entry.scope == scope)
            .expect("an entry")
    };
    let e1_scope = bounded_read_commit::synthetic_scope(
        state.root().warp_id,
        EchoOperationInvocationIdV1(invocation_of(E1)),
    );
    let f1 = entries
        .iter()
        .position(|entry| {
            entry.disposition
                == TickReceiptDisposition::Rejected(TickReceiptRejection::FootprintConflict)
        })
        .expect("F1 is rejected for conflict");
    assert_eq!(entries[f1].scope, nodes.shared);
    let e1_entry = u32::try_from(entry_of(e1_scope)).unwrap();
    assert_eq!(
        material.tick_receipt.blocked_by(f1),
        &[e1_entry],
        "F1 is blocked by E1"
    );
    assert!(matches!(
        outcome(F1),
        Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(_))
    ));
    // E1, E3 and F2 wrote: their atoms are in the committed state.
    assert_eq!(
        atom_of(&state, nodes.shared).as_deref(),
        Some(&b"effect"[..])
    );
    assert_eq!(
        atom_of(&state, nodes.effect_only).as_deref(),
        Some(&b"effect"[..])
    );
    assert_eq!(
        atom_of(&state, nodes.fixed_only).as_deref(),
        Some(&b"after"[..])
    );
}

/// #1258 review, finding 2: a `PackageChanged` effect is refused alone; a
/// fixed peer in the same unit still commits, with no runtime error.
#[test]
fn a_changed_package_refuses_only_its_effect() {
    let nodes = nodes();
    let mut state = state_with(&[nodes.shared, nodes.fixed_only]);
    let changed = EffectTickResultV1::Refused {
        arm: EchoOperationEffectArmV1::PackageChanged,
        units: Some(0),
        output: Vec::new(),
    };
    let batch = vec![
        effect(E1, &state, nodes.shared, changed),
        fixed(F2, &state, nodes.fixed_only),
    ];
    let EchoOperationActionBatchSettlementV1::Commit(material) = settle(batch, &mut state) else {
        panic!("the fixed peer's unit commits");
    };
    let [(e1, EchoOperationActionOutcomeV1::Effect(result)), (f2, EchoOperationActionOutcomeV1::Committed(_))] =
        &material.outcomes[..]
    else {
        panic!("E1 refused and F2 committed: {:?}", material.outcomes);
    };
    assert_eq!((*e1, *f2), ([E1; 32], [F2; 32]));
    assert_eq!(result.arm, EchoOperationEffectArmV1::PackageChanged);
    assert_eq!(
        atom_of(&state, nodes.fixed_only).as_deref(),
        Some(&b"after"[..])
    );
    assert_eq!(
        atom_of(&state, nodes.shared).as_deref(),
        Some(&b"before"[..])
    );
}

/// An ordinary terminal refusal of an evaluated effect, before a patch.
fn refused() -> EffectTickResultV1 {
    EffectTickResultV1::Refused {
        arm: EchoOperationEffectArmV1::EvaluationRefused(EchoOperationEffectEvaluationRefusalV1 {
            stage: EchoOperationEffectEvaluationStageV1::Evaluation,
            detail: "the program refused".to_owned(),
            observation: Some(crate::EchoOperationEffectFailedObservationV1 {
                reads_digest: [0xe1; 32],
                staged_digest: [0xe2; 32],
                staged_count: 0,
            }),
        }),
        units: Some(7),
        output: Vec::new(),
    }
}

/// #1258 review (recovery): a refused E1 still holds its keys, so F1 is
/// rejected blocked by E1's refused entry (C021 rules 2 and 4). The receipt
/// reconstructs from its retained parts, as provenance reads it back.
#[test]
fn a_refused_effect_blocker_reconstructs_from_retained_parts() {
    let nodes = nodes();
    let mut state = state_with(&[nodes.shared, nodes.fixed_only]);
    let batch = vec![
        effect(E1, &state, nodes.shared, refused()),
        fixed(F1, &state, nodes.shared),
        fixed(F2, &state, nodes.fixed_only),
    ];
    let EchoOperationActionBatchSettlementV1::Commit(material) = settle(batch, &mut state) else {
        panic!("F2 commits");
    };
    let receipt = &material.tick_receipt;
    assert_eq!(
        receipt.entries()[0].disposition,
        TickReceiptDisposition::Rejected(TickReceiptRejection::ExecutableOperationObstruction),
        "E1 is refused"
    );
    assert_eq!(receipt.blocked_by(1), &[0], "F1 is blocked by E1");
    let blocked_by = (0..receipt.entries().len())
        .map(|entry| receipt.blocked_by(entry).to_vec())
        .collect();
    let retained =
        TickReceipt::try_from_retained_parts(receipt.tx(), receipt.entries().to_vec(), blocked_by)
            .expect("the retained receipt reconstructs");
    assert_eq!(retained.entries(), receipt.entries());
    assert_eq!(retained.blocked_by(1), &[0]);
}

/// #1258 review (no-commit path): E1 refused, F1 blocked by E1's keys and a
/// stale bounded read: nothing commits. The unit records its attempt
/// without a runtime error; F1 is a key deferral and stays pending (no
/// receipt carries its blockers), E1 and the read stay terminal.
#[test]
fn an_effect_blocked_fixed_operation_in_a_no_commit_unit_stays_pending() {
    let nodes = nodes();
    let mut state = state_with(&[nodes.shared]);
    let root_before = state.state_root();
    let read = SchedulerEchoOperationCandidateV1 {
        submission_id: [9; 32],
        ingress_id: [9; 32],
        scope: bounded_read_commit::synthetic_scope(
            state.root().warp_id,
            EchoOperationInvocationIdV1([0x99; 32]),
        ),
        rule_id: [0x5f; 32],
        preparation: EchoOperationPreparationV1::BoundedRead(Box::new(
            EchoOperationBoundedReadPreparationV1 {
                arm: EchoOperationBoundedReadArmV1::RefusedStale {
                    invocation_id: EchoOperationInvocationIdV1([0x99; 32]),
                    evaluation_basis_id: EchoOperationEvaluationBasisIdV1([0x98; 32]),
                },
                observation: None,
            },
        )),
    };
    let batch = vec![
        effect(E1, &state, nodes.shared, refused()),
        fixed(F1, &state, nodes.shared),
        read,
    ];
    let state_root_before = state.state_root();
    let settled = settlement::settle_action_batch_v1(
        batch,
        writer_head(),
        &mut state,
        &mut crate::tick_patch::StateJournal::default(),
        state_root_before,
        GlobalTick::from_raw(1),
        crate::POLICY_ID_NO_POLICY_V0,
        true,
    )
    .expect("the unit settles without a runtime error");
    let EchoOperationActionBatchSettlementV1::NoCommit(decisions) = settled else {
        panic!("nothing commits");
    };
    assert_eq!(state.state_root(), root_before);
    let arms = decisions
        .iter()
        .map(|(submission, _, decision)| (submission[0], decision))
        .collect::<Vec<_>>();
    let [(E1, EchoOperationNoCommitDecisionV1::Effect(result)), (F1, f1), (9, EchoOperationNoCommitDecisionV1::BoundedRead(_))] =
        &arms[..]
    else {
        panic!("E1, F1 and the read, in ingress order: {arms:?}");
    };
    assert!(matches!(
        result.arm,
        EchoOperationEffectArmV1::EvaluationRefused(_)
    ));
    assert!(
        matches!(f1, EchoOperationNoCommitDecisionV1::KeyDeferral),
        "F1 is a key deferral: {f1:?}"
    );
    assert!(f1.is_pending());
}

#[path = "effect_failure_rows_tests.rs"]
mod failure_rows;
