// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! The failure rows of the effect profile in one Action batch, and the
//! batch's independence from the order its members arrive in
//! (flyingrobots/echo#1251, slice (c) of flyingrobots/echo#1226).
//!
//! Each row is one test at the settlement boundary, with effect members
//! built as the Tick's effect pass hands them over (see the parent module).
//! Expected values come from the rulings, not from the code under test:
//! C002 R3 and the reconciliation's M1/M2 split (one-admission-path.md,
//! "Oversized and non-fitting proposals"), C019 rule 4 (coverage), C021
//! rules 1 to 4 (selection and key interference) and R15 of #1258 (an M2
//! deferral retains nothing). Every refusing row also checks that the
//! refused member published nothing: its targets keep their parent atoms.
//!
//! Which ruling each row follows (made without counsel; codex re-review
//! queued):
//! - "Language failure with staged effects (R8)" in #1251 is C002 R8 as
//!   C017 carries it into #1026 (decisions, "R8: every `FootprintMismatch`
//!   exit of the deriver is an invariant violation"), not the later R8 of
//!   #1258 (`PackageChanged`). Its abort is witnessed by the C021 rule 8
//!   witness in the parent module and, through a real Tick, by
//!   `a_faulted_effect_is_violated_and_nothing_commits`. The language
//!   failure row here is the other half: a program that fails after staging
//!   writes reaches settlement as `EffectTickResultV1::Refused`, which by
//!   type carries no patch, so its staged writes cannot be published.
//! - A derived footprint outside the declared keys is C019 rule 4's
//!   terminal `RefusedOutsideKeys`, not a C002 R8 violation: R8 governs the
//!   deriver's own `FootprintMismatch` (derived operations against their
//!   write set), while coverage compares a correct derivation with the
//!   invocation's declaration, which C019 rule 4 decides separately.
//! - The arrival-order fuzz here covers settlement's input order. The
//!   Tick's effect pass is covered through a real Tick by
//!   `effect_batch_decisions_are_independent_of_submission_order`
//!   (`trusted_runtime_host/effect_tick_tests.rs`).

use super::*;

/// Ruling C002 R3 / C021 rule 6: the Tick's patch-operation limit.
const LIMIT: usize = ACTION_BATCH_OPERATION_LIMIT_V1;

/// `count` distinct nodes named after `prefix`.
fn many(prefix: &str, count: usize) -> Vec<NodeKey> {
    (0..count).map(|i| node(&format!("{prefix}-{i}"))).collect()
}

/// The patch writing each target's alpha atom to `effect`, and its exact
/// footprint.
fn derived_writes(targets: &[NodeKey]) -> (WarpTickPatchV1, Footprint) {
    let mut ops = Vec::with_capacity(targets.len());
    let mut slots = Vec::with_capacity(targets.len());
    let mut footprint = Footprint::default();
    for target in targets {
        let (patch, single) = derived_write(*target, b"effect");
        ops.extend(patch.ops().iter().cloned());
        slots.push(crate::SlotId::Attachment(AttachmentKey::node_alpha(
            *target,
        )));
        for key in single.a_write.iter() {
            footprint.a_write.insert(*key);
        }
    }
    let patch = WarpTickPatchV1::new(
        crate::POLICY_ID_NO_POLICY_V0,
        [0x5e; 32],
        TickCommitStatus::Committed,
        slots.clone(),
        slots,
        ops,
    );
    (patch, footprint)
}

/// An effect member whose declared keys are exactly the writes of
/// `declared`, with what the effect pass produced for it.
fn effect_over(
    label: u8,
    state: &WorldlineState,
    declared: &[NodeKey],
    result: EffectTickResultV1,
) -> SchedulerEchoOperationCandidateV1 {
    let (_, footprint) = derived_writes(declared);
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

/// What the pass produced for an effect that derived writes to `targets`.
fn derived_over(targets: &[NodeKey], label: u8) -> EffectTickResultV1 {
    let (patch, footprint) = derived_writes(targets);
    EffectTickResultV1::Derived {
        patch,
        footprint,
        output: vec![0xa0 + label],
        units: 40 + u64::from(label),
    }
}

/// The selection pass's decision for `label` over `batch` in ingress order
/// (ruling C021 rules 1 to 4), so a row's `Deferred` input is the pass's
/// decision, not an assumption.
fn plan_defers(batch: &[SchedulerEchoOperationCandidateV1], label: u8) -> bool {
    let mut ordered = batch.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|candidate| candidate.ingress_id);
    let inputs = ordered
        .iter()
        .map(|candidate| settlement::selection_input_v1(&candidate.preparation))
        .collect::<Vec<_>>();
    let plan = settlement::plan_v1(
        &inputs,
        ACTION_BATCH_FOOTPRINT_COMPARISON_LIMIT_V1,
        ACTION_BATCH_BLOCKER_EVIDENCE_LIMIT_V1,
        LIMIT,
    );
    let position = ordered
        .iter()
        .position(|candidate| candidate.submission_id == [label; 32])
        .expect("the member is in the batch");
    matches!(
        plan.decisions[position],
        settlement::SelectionDecisionV1::EffectDeferred(_)
    )
}

fn committed(
    state: &mut WorldlineState,
    batch: Vec<SchedulerEchoOperationCandidateV1>,
) -> EchoOperationActionBatchCommitMaterialV1 {
    match settle(batch, state) {
        EchoOperationActionBatchSettlementV1::Commit(material) => material,
        EchoOperationActionBatchSettlementV1::NoCommit(decisions) => {
            panic!("the unit commits: {decisions:?}")
        }
    }
}

fn outcome_of(
    material: &EchoOperationActionBatchCommitMaterialV1,
    label: u8,
) -> Option<&EchoOperationActionOutcomeV1> {
    material
        .outcomes
        .iter()
        .find(|(submission, _)| *submission == [label; 32])
        .map(|(_, outcome)| outcome)
}

fn effect_arm(
    material: &EchoOperationActionBatchCommitMaterialV1,
    label: u8,
) -> &EchoOperationEffectArmV1 {
    match outcome_of(material, label) {
        Some(EchoOperationActionOutcomeV1::Effect(result)) => &result.arm,
        other => panic!("member {label} has an effect outcome: {other:?}"),
    }
}

/// No partial publication: each target still holds its parent atom.
fn untouched(state: &WorldlineState, targets: &[NodeKey]) {
    for target in targets {
        assert_eq!(
            atom_of(state, *target).as_deref(),
            Some(&b"before"[..]),
            "a refused or pending member published nothing to {target:?}"
        );
    }
}

/// A fixed peer that commits on its own node, so the unit commits and the
/// refused member's absence from the patch is observable.
fn peer(state: &WorldlineState, target: NodeKey) -> SchedulerEchoOperationCandidateV1 {
    fixed(F2, state, target)
}

/// Row: a language failure. The program completed with a failure after it
/// staged effects; evaluation refuses it. Terminal, with an obstruction
/// entry; none of its staged writes is published, and its peer commits.
#[test]
fn row_language_failure_is_terminal_and_publishes_nothing() {
    let nodes = nodes();
    let staged = many("staged", 3);
    let mut existing = staged.clone();
    existing.push(nodes.fixed_only);
    let mut state = state_with(&existing);
    let language_failure = EffectTickResultV1::Refused {
        arm: EchoOperationEffectArmV1::EvaluationRefused(EchoOperationEffectEvaluationRefusalV1 {
            stage: EchoOperationEffectEvaluationStageV1::Evaluation,
            detail: "the program failed after staging three writes".to_owned(),
            observation: Some(crate::EchoOperationEffectFailedObservationV1 {
                reads_digest: [0xe1; 32],
                staged_digest: [0xe2; 32],
                staged_count: 3,
            }),
        }),
        units: Some(9),
        output: vec![0xf1],
    };
    let batch = vec![
        effect_over(E1, &state, &staged, language_failure),
        peer(&state, nodes.fixed_only),
    ];
    let material = committed(&mut state, batch);
    assert!(matches!(
        effect_arm(&material, E1),
        EchoOperationEffectArmV1::EvaluationRefused(_)
    ));
    assert!(material.pending.is_empty(), "the failure is terminal");
    assert_eq!(
        material.tick_receipt.entries()[0].disposition,
        TickReceiptDisposition::Rejected(TickReceiptRejection::ExecutableOperationObstruction)
    );
    untouched(&state, &staged);
    assert_eq!(
        atom_of(&state, nodes.fixed_only).as_deref(),
        Some(&b"after"[..])
    );
}

/// Row: a derivation refusal that is not a violation. Terminal for the
/// effect alone; the unit does not abort.
#[test]
fn row_derivation_refusal_is_terminal_for_the_effect_alone() {
    let nodes = nodes();
    let mut state = state_with(&[nodes.effect_only, nodes.fixed_only]);
    let refusal = EffectTickResultV1::Refused {
        arm: EchoOperationEffectArmV1::DerivationRefused(EchoOperationEffectDerivationRefusalV1 {
            kind: Kind::SchemaViolation,
            detail: "the staged target was deleted".to_owned(),
        }),
        units: Some(11),
        output: Vec::new(),
    };
    let batch = vec![
        effect_over(E1, &state, &[nodes.effect_only], refusal),
        peer(&state, nodes.fixed_only),
    ];
    let material = committed(&mut state, batch);
    assert!(matches!(
        effect_arm(&material, E1),
        EchoOperationEffectArmV1::DerivationRefused(_)
    ));
    untouched(&state, &[nodes.effect_only]);
    assert_eq!(
        atom_of(&state, nodes.fixed_only).as_deref(),
        Some(&b"after"[..])
    );
}

/// Row M1 (oversized): a patch of `LIMIT + 1` operations cannot fit even
/// alone. Terminal `BudgetExceeded` with its count and the limit; nothing
/// of it is published.
#[test]
fn row_m1_an_oversized_patch_is_terminal_budget_exceeded() {
    let nodes = nodes();
    let targets = many("oversized", LIMIT + 1);
    let mut existing = targets.clone();
    existing.push(nodes.fixed_only);
    let mut state = state_with(&existing);
    let batch = vec![
        effect_over(E1, &state, &targets, derived_over(&targets, E1)),
        peer(&state, nodes.fixed_only),
    ];
    let material = committed(&mut state, batch);
    assert!(
        matches!(
            outcome_of(&material, F2),
            Some(EchoOperationActionOutcomeV1::Committed(_))
        ),
        "M1 is terminal for the effect alone: its peer commits"
    );
    assert_eq!(
        effect_arm(&material, E1),
        &EchoOperationEffectArmV1::BudgetExceeded {
            operations: (LIMIT + 1) as u64,
            limit: LIMIT as u64,
        }
    );
    assert!(material.pending.is_empty(), "M1 is terminal, never pending");
    untouched(&state, &targets);
}

/// The M1 boundary: a patch of exactly `LIMIT` operations, alone, commits.
#[test]
fn row_m1_boundary_an_exact_fit_commits() {
    let targets = many("exact-fit", LIMIT);
    let mut state = state_with(&targets);
    let batch = vec![effect_over(
        E1,
        &state,
        &targets,
        derived_over(&targets, E1),
    )];
    let material = committed(&mut state, batch);
    assert!(matches!(
        effect_arm(&material, E1),
        EchoOperationEffectArmV1::Committed { .. }
    ));
    for target in &targets {
        assert_eq!(atom_of(&state, *target).as_deref(), Some(&b"effect"[..]));
    }
}

/// Row M2 (non-fitting): a patch of `LIMIT` operations fits alone, but an
/// earlier fixed operation took one. `DeferredCapacity`: pending, no
/// outcome, no receipt entry, nothing published (R15: nothing retained).
#[test]
fn row_m2_a_non_fitting_patch_stays_pending_without_an_entry() {
    let nodes = nodes();
    let targets = many("non-fitting", LIMIT);
    let mut existing = targets.clone();
    existing.push(nodes.fixed_only);
    let mut state = state_with(&existing);
    let batch = vec![
        fixed(F1, &state, nodes.fixed_only),
        effect_over(E2, &state, &targets, derived_over(&targets, E2)),
    ];
    let material = committed(&mut state, batch);
    assert_eq!(material.pending, vec![[E2; 32]], "M2 stays pending");
    assert!(outcome_of(&material, E2).is_none(), "M2 records no outcome");
    assert_eq!(
        material.tick_receipt.entries().len(),
        1,
        "only the fixed operation takes an entry"
    );
    untouched(&state, &targets);
    assert_eq!(
        atom_of(&state, nodes.fixed_only).as_deref(),
        Some(&b"after"[..])
    );
}

/// Row: a derived footprint outside the declared keys (C019 rule 4) is a
/// terminal refusal, never a conflict, and publishes nothing, not even the
/// covered part of its patch.
#[test]
fn row_outside_keys_is_terminal_and_publishes_nothing() {
    let nodes = nodes();
    let mut state = state_with(&[nodes.shared, nodes.effect_only, nodes.fixed_only]);
    let both = [nodes.shared, nodes.effect_only];
    let batch = vec![
        effect_over(E1, &state, &[nodes.shared], derived_over(&both, E1)),
        peer(&state, nodes.fixed_only),
    ];
    let material = committed(&mut state, batch);
    assert!(matches!(
        effect_arm(&material, E1),
        EchoOperationEffectArmV1::RefusedOutsideKeys { .. }
    ));
    untouched(&state, &both);
}

/// Row: a duplicate ingress identity is refused for the whole batch before
/// anything is decided; the state is unchanged.
#[test]
fn row_duplicate_ingress_refuses_the_batch() {
    let nodes = nodes();
    let mut state = state_with(&[nodes.shared, nodes.effect_only]);
    let root_before = state.state_root();
    let first = effect_over(E1, &state, &[nodes.shared], derived(nodes.shared, E1));
    let mut second = effect_over(
        E3,
        &state,
        &[nodes.effect_only],
        derived(nodes.effect_only, E3),
    );
    second.ingress_id = first.ingress_id;
    let state_root_before = state.state_root();
    let refused = settlement::settle_action_batch_v1(
        vec![first, second],
        writer_head(),
        &mut state,
        &mut crate::tick_patch::StateJournal::default(),
        state_root_before,
        GlobalTick::from_raw(1),
        crate::POLICY_ID_NO_POLICY_V0,
        false,
    );
    assert!(matches!(
        refused,
        Err(EchoOperationCommitErrorV1::DuplicateCandidateIngress)
    ));
    assert_eq!(state.state_root(), root_before);
}

/// Row: two submissions of the same effect (same keys, distinct ingress).
/// The first in ingress order commits; the duplicate interferes with its
/// keys and is a key deferral: pending, never evaluated, no entry.
#[test]
fn row_a_duplicate_effect_is_deferred_by_the_first() {
    let nodes = nodes();
    let mut state = state_with(&[nodes.shared]);
    let batch = vec![
        effect_over(E1, &state, &[nodes.shared], derived(nodes.shared, E1)),
        effect_over(E2, &state, &[nodes.shared], EffectTickResultV1::Deferred),
    ];
    assert!(plan_defers(&batch, E2), "the selection pass defers E2");
    let material = committed(&mut state, batch);
    assert!(matches!(
        effect_arm(&material, E1),
        EchoOperationEffectArmV1::Committed { .. }
    ));
    assert_eq!(material.pending, vec![[E2; 32]]);
    assert!(outcome_of(&material, E2).is_none());
    assert_eq!(material.tick_receipt.entries().len(), 1);
}

/// Row: an effect after an accepted fixed operation on the same key
/// (C021 rule 4, `[F, E]`): the effect is a key deferral, the fixed
/// operation commits.
#[test]
fn row_an_effect_conflicting_with_an_earlier_fixed_operation_is_deferred() {
    let nodes = nodes();
    let mut state = state_with(&[nodes.shared]);
    let batch = vec![
        fixed(F1, &state, nodes.shared),
        effect_over(E2, &state, &[nodes.shared], EffectTickResultV1::Deferred),
    ];
    assert!(plan_defers(&batch, E2), "the selection pass defers E2");
    let material = committed(&mut state, batch);
    assert_eq!(material.pending, vec![[E2; 32]]);
    assert!(matches!(
        outcome_of(&material, F1),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
    assert_eq!(
        atom_of(&state, nodes.shared).as_deref(),
        Some(&b"after"[..])
    );
}

/// Row: the selection pass and settlement disagree (the pass handed over a
/// derived result for an effect the plan defers). Settlement refuses with a
/// runtime error rather than publish an unselected patch.
#[test]
fn row_a_derived_result_for_a_deferred_effect_is_refused() {
    let nodes = nodes();
    let mut state = state_with(&[nodes.shared]);
    let root_before = state.state_root();
    let state_root_before = state.state_root();
    let settled = settlement::settle_action_batch_v1(
        vec![
            effect_over(E1, &state, &[nodes.shared], derived(nodes.shared, E1)),
            effect_over(E2, &state, &[nodes.shared], derived(nodes.shared, E2)),
        ],
        writer_head(),
        &mut state,
        &mut crate::tick_patch::StateJournal::default(),
        state_root_before,
        GlobalTick::from_raw(1),
        crate::POLICY_ID_NO_POLICY_V0,
        false,
    );
    assert!(settled.is_err(), "an unselected patch is never settled");
    assert_eq!(state.state_root(), root_before);
}

// ---------------------------------------------------------------------------
// Batch-order fuzz
// ---------------------------------------------------------------------------

/// The members of the mixed fuzz batch, by label: every kind and every
/// row above that can share a unit without aborting it.
const MIXED: [u8; 9] = [E1, F1, E2, E3, F2, 6, 7, 8, 9];

/// Builds the mixed batch's members in `order`. Ingress identities are the
/// labels, so the canonical (ingress) order is `MIXED`; the members arrive
/// in `order`, as parallel workers might hand them over.
fn mixed_batch(
    state: &WorldlineState,
    nodes: &Nodes,
    extra: &[NodeKey],
    order: &[u8],
) -> Vec<SchedulerEchoOperationCandidateV1> {
    order
        .iter()
        .map(|label| match *label {
            E1 => effect_over(E1, state, &[nodes.shared], derived(nodes.shared, E1)),
            F1 => fixed(F1, state, nodes.shared),
            E2 => effect_over(E2, state, &[nodes.shared], EffectTickResultV1::Deferred),
            E3 => effect_over(
                E3,
                state,
                &[nodes.effect_only],
                derived(nodes.effect_only, E3),
            ),
            F2 => fixed(F2, state, nodes.fixed_only),
            // M1: oversized.
            6 => {
                let targets = &extra[..=LIMIT];
                effect_over(6, state, targets, derived_over(targets, 6))
            }
            // Outside its keys.
            7 => effect_over(
                7,
                state,
                &[extra[LIMIT + 1]],
                derived_over(&[extra[LIMIT + 1], extra[LIMIT + 2]], 7),
            ),
            // A language failure.
            8 => effect_over(8, state, &[extra[LIMIT + 3]], refused()),
            // M2: fits alone, not after the earlier commits.
            9 => {
                let targets = &extra[LIMIT + 4..2 * LIMIT + 4];
                effect_over(9, state, targets, derived_over(targets, 9))
            }
            other => panic!("no member {other}"),
        })
        .collect()
}

/// Everything a settled batch decides, in a form two runs can compare.
fn fingerprint(
    material: &EchoOperationActionBatchCommitMaterialV1,
    state: &WorldlineState,
) -> (Hash, Hash, String, Vec<Hash>) {
    (
        state.state_root(),
        material.tick_receipt.digest(),
        format!("{:?}", material.outcomes),
        material.pending.clone(),
    )
}

/// Ingress permutations of the mixed batch: every arrival order settles to
/// the same state root, receipt, outcomes and pending set as the canonical
/// order, and that canonical result is the ruled one.
#[test]
fn mixed_batch_decisions_are_independent_of_arrival_order() {
    let nodes = nodes();
    let extra = many("fuzz", 2 * LIMIT + 4);
    let mut existing = extra.clone();
    existing.extend([nodes.shared, nodes.effect_only, nodes.fixed_only]);
    let parent = state_with(&existing);

    let settle_in = |order: &[u8]| {
        let mut state = parent.clone();
        let batch = mixed_batch(&parent, &nodes, &extra, order);
        let material = committed(&mut state, batch);
        (fingerprint(&material, &state), material, state)
    };

    let (expected, material, state) = settle_in(&MIXED);
    // The canonical result is the ruled one.
    assert!(matches!(
        effect_arm(&material, E1),
        EchoOperationEffectArmV1::Committed { .. }
    ));
    assert!(matches!(
        outcome_of(&material, F1),
        Some(EchoOperationActionOutcomeV1::RejectedFootprintConflict(_))
    ));
    assert!(matches!(
        effect_arm(&material, E3),
        EchoOperationEffectArmV1::Committed { .. }
    ));
    assert!(matches!(
        outcome_of(&material, F2),
        Some(EchoOperationActionOutcomeV1::Committed(_))
    ));
    assert!(matches!(
        effect_arm(&material, 6),
        EchoOperationEffectArmV1::BudgetExceeded { .. }
    ));
    assert!(matches!(
        effect_arm(&material, 7),
        EchoOperationEffectArmV1::RefusedOutsideKeys { .. }
    ));
    assert!(matches!(
        effect_arm(&material, 8),
        EchoOperationEffectArmV1::EvaluationRefused(_)
    ));
    assert_eq!(
        material.pending,
        vec![[E2; 32], [9; 32]],
        "E2 (keys) and 9 (M2)"
    );
    untouched(&state, &extra);

    // A fixed-seed shuffle (xorshift), so a failure reproduces exactly.
    let mut seed: u64 = 0x1251_c0de_5eed_0001;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut order = MIXED;
    let mut reversed = MIXED;
    reversed.reverse();
    let mut orders = vec![reversed];
    for _ in 0..64 {
        for i in (1..order.len()).rev() {
            let j = usize::try_from(next() % (i as u64 + 1)).unwrap();
            order.swap(i, j);
        }
        orders.push(order);
    }
    for order in orders {
        let (actual, _, _) = settle_in(&order);
        assert_eq!(
            actual, expected,
            "arrival order {order:?} changed the batch"
        );
    }
}
