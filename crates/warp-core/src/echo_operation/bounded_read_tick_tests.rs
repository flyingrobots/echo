// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! A bounded read dispatched by preparation and settled by the one Action
//! batch authority (flyingrobots/echo#1047), on the retained
//! compiler-produced package.
//!
//! The boundary is the scheduler's own prepare-settle-commit pair:
//! `prepare_operation_v1`, with the production evaluation step, and
//! `settle_action_batch_v1`, the only Action-batch commit authority. Nothing
//! is mocked: the evaluator is `BoundedReadEvaluator` on the frozen parent.
//! Admission of the kind is not on this stack yet, so the admitted record is
//! built through `build_admitted_invocation_v1`, the constructor admission
//! uses. The public tick is witnessed in `tests/bounded_read_tick_tests.rs`.
//!
//! Expected values come from the rulings, not from the code under test:
//! C003 and C014 K5 (a commit without effects), C006 (the synthetic scope
//! `NodeKey { R, NodeId(I) }`), C014 K1 (coverage by declared pair) and K6
//! (no reservation).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use super::bounded_read_evaluator::tests::{
    admitted_on, atom, basis, document, input, installed, key, state, M,
};
use super::*;
use crate::NodeId;

/// The writer head of the evaluator fixture's basis.
fn head(state: &WorldlineState) -> WriterHeadKey {
    basis(state).writer_head()
}

/// The fixture's basis after `snapshot` committed at `tick`.
fn basis_after(
    state: &WorldlineState,
    snapshot: &Snapshot,
    tick: u64,
) -> EchoOperationEvaluationBasisV1 {
    let origin = basis(state);
    EchoOperationEvaluationBasisV1::new(
        origin.writer_head(),
        WorldlineTick::from_raw(tick),
        Some(GlobalTick::from_raw(tick)),
        state.state_root(),
        snapshot.hash,
        origin.application_basis(),
    )
}

/// C006: `NodeKey { R, NodeId(I) }`, `R` the root warp of the worldline and
/// `I` the invocation identity.
fn synthetic_scope(state: &WorldlineState, admitted: &AdmittedEchoOperationInvocation) -> NodeKey {
    NodeKey {
        warp_id: state.root().warp_id,
        local_id: NodeId(admitted.invocation_id.as_hash()),
    }
}

/// A read of node `first` expecting `hello`, admitted on `on`.
fn hello_read(
    installed: &InstalledEchoOperation,
    state: &WorldlineState,
    on: EchoOperationEvaluationBasisV1,
) -> AdmittedEchoOperationInvocation {
    let first = key(state, "first");
    admitted_on(
        installed,
        on,
        input(first, document(), b"hello"),
        vec![first],
    )
}

/// Production preparation on `state`, at the current basis `current`.
fn prepare(
    installed: &InstalledEchoOperation,
    admitted: &AdmittedEchoOperationInvocation,
    state: &WorldlineState,
    current: EchoOperationEvaluationBasisV1,
) -> EchoOperationPreparationV1 {
    prepare_operation_v1(
        Some(installed),
        admitted.clone(),
        current,
        state,
        crate::POLICY_ID_NO_POLICY_V0,
        &admitted.evaluation_authority,
        false,
    )
}

fn candidate(
    ordinal: u8,
    state: &WorldlineState,
    admitted: &AdmittedEchoOperationInvocation,
    preparation: EchoOperationPreparationV1,
) -> SchedulerEchoOperationCandidateV1 {
    SchedulerEchoOperationCandidateV1 {
        submission_id: [100 + ordinal; 32],
        ingress_id: [110 + ordinal; 32],
        scope: synthetic_scope(state, admitted),
        rule_id: admitted.installed_operation_id.as_hash(),
        preparation,
    }
}

/// Settles `candidates` on `state` through the one Action-batch authority.
fn settle(
    state: &mut WorldlineState,
    candidates: Vec<SchedulerEchoOperationCandidateV1>,
    global_tick: u64,
) -> EchoOperationActionBatchCommitMaterialV1 {
    let writer_head = head(state);
    let state_root_before = state.state_root();
    settlement::settle_action_batch_v1(
        candidates,
        writer_head,
        state,
        &mut crate::tick_patch::StateJournal::default(),
        state_root_before,
        GlobalTick::from_raw(global_tick),
        crate::POLICY_ID_NO_POLICY_V0,
        true,
    )
    .expect("the batch settles")
    .into_commit()
    .expect("a candidate commits")
}

fn committed(outcome: &EchoOperationActionOutcomeV1) -> &EchoOperationReceiptV1 {
    match outcome {
        EchoOperationActionOutcomeV1::Committed(receipt) => receipt,
        other => panic!("expected a committed read, got {other:?}"),
    }
}

/// C003 witness 1 and C014 K5, at the settlement boundary: a read alone in
/// its Tick is a commit without effects.
#[test]
fn bounded_read_commits_read_only_action() {
    let installed = installed();
    let mut state = state(atom(document(), b"hello"), None);
    // Tick 1 gives the frontier a parent commit to name.
    let origin = basis(&state);
    let first = hello_read(&installed, &state, origin);
    let preparation = prepare(&installed, &first, &state, origin);
    let batch = vec![candidate(0, &state, &first, preparation)];
    let tick_one = settle(&mut state, batch, 1);
    committed(&tick_one.outcomes[0].1);

    let root_before = state.state_root();
    let on = basis_after(&state, &tick_one.snapshot, 1);
    let second = hello_read(&installed, &state, on);
    let preparation = prepare(&installed, &second, &state, on);
    // The committed preparation retains the evaluation the observation is
    // built from (flyingrobots/echo#1054): the value read from the parent.
    let EchoOperationPreparationV1::Prepared(prepared) = &preparation else {
        panic!("the read prepares: {preparation:?}");
    };
    let evaluation = prepared.bounded_read_evaluation().expect("retained");
    assert_eq!(
        evaluation.outcome,
        bounded_read_evaluator::BoundedReadOutcome::Value(
            encode_canonical_cbor_v1(&CanonicalValueV1::Bytes(b"hello".to_vec())).unwrap()
        )
    );
    let batch = vec![candidate(1, &state, &second, preparation)];
    let tick_two = settle(&mut state, batch, 2);
    let receipt = committed(&tick_two.outcomes[0].1);

    // The state root is unchanged and the patch is empty.
    assert_eq!(tick_two.snapshot.state_root, root_before);
    assert_eq!(state.state_root(), root_before);
    assert!(tick_two.patch.ops().is_empty());
    // A new commit identity naming the previous one as parent.
    assert_ne!(tick_two.snapshot.hash, tick_one.snapshot.hash);
    assert_eq!(tick_two.snapshot.parents, [tick_one.snapshot.hash]);
    // The frontier tick is one higher, and the Tick carries its pass's
    // global tick.
    assert_eq!(state.current_tick(), WorldlineTick::from_raw(2));
    assert_eq!(receipt.worldline_tick_after, WorldlineTick::from_raw(2));
    assert_eq!(receipt.commit_global_tick, Some(GlobalTick::from_raw(2)));
    assert_eq!(receipt.state_root_before, root_before);
    assert_eq!(receipt.state_root_after, root_before);
    assert_eq!(receipt.commit_id, tick_two.snapshot.hash);
    // The tick receipt is bound into the commit identity.
    let parents = [tick_one.snapshot.hash];
    let bound = crate::snapshot::compute_commit_hash_for_receipt(
        &root_before,
        &parents,
        &tick_two.patch.digest(),
        tick_two.patch.policy_id(),
        Some(&tick_two.tick_receipt),
    );
    let unbound = crate::snapshot::compute_commit_hash_for_receipt(
        &root_before,
        &parents,
        &tick_two.patch.digest(),
        tick_two.patch.policy_id(),
        None,
    );
    assert_eq!(tick_two.snapshot.hash, bound);
    assert_ne!(bound, unbound);
    assert_eq!(receipt.tick_receipt_digest, tick_two.tick_receipt.digest());
    // The receipt entry is applied under the synthetic scope (C006).
    let entries = tick_two.tick_receipt.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].scope, synthetic_scope(&state, &second));
    assert_eq!(entries[0].disposition, TickReceiptDisposition::Applied);
    // Two identical reads in successive ticks have distinct receipts.
    let first_receipt = committed(&tick_one.outcomes[0].1);
    assert_ne!(first_receipt.receipt_digest, receipt.receipt_digest);
}

/// C014 K6: two successful reads of the same atom in one Tick both commit; a
/// read reserves nothing.
#[test]
fn two_same_atom_reads_both_commit() {
    let installed = installed();
    let mut state = state(atom(document(), b"hello"), None);
    let root_before = state.state_root();
    let on = basis(&state);
    let first = key(&state, "first");
    let reads = [
        hello_read(&installed, &state, on),
        admitted_on(
            &installed,
            on,
            input(first, document(), b"hello"),
            vec![first],
        ),
    ];
    let batch = reads
        .iter()
        .zip(0_u8..)
        .map(|(admitted, ordinal)| {
            let preparation = prepare(&installed, admitted, &state, on);
            candidate(ordinal, &state, admitted, preparation)
        })
        .collect();
    let material = settle(&mut state, batch, 1);
    assert_eq!(material.outcomes.len(), 2);
    for (_, outcome) in &material.outcomes {
        committed(outcome);
    }
    assert!(material
        .tick_receipt
        .entries()
        .iter()
        .all(|entry| entry.disposition == TickReceiptDisposition::Applied));
    assert_eq!(material.snapshot.state_root, root_before);
}

/// Counts the evaluator calls preparation makes, delegating to the
/// production step.
struct CountingCall(usize);

impl admitted_evaluator::EvaluationCall for CountingCall {
    fn call(
        &mut self,
        evaluator: &dyn admitted_evaluator::AdmittedEvaluator,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &admitted_evaluator::FrozenParent<'_>,
    ) -> Result<admitted_evaluator::EvaluationVerdict, admitted_evaluator::InfrastructureFault>
    {
        self.0 += 1;
        admitted_evaluator::ProductionCall.call(evaluator, admitted, parent)
    }
}

fn prepare_counting(
    installed: &InstalledEchoOperation,
    admitted: &AdmittedEchoOperationInvocation,
    state: &WorldlineState,
    current: EchoOperationEvaluationBasisV1,
) -> (EchoOperationPreparationV1, usize) {
    let mut call = CountingCall(0);
    let preparation = prepare_operation_through_v1(
        Some(installed),
        admitted.clone(),
        current,
        state,
        crate::POLICY_ID_NO_POLICY_V0,
        &admitted.evaluation_authority,
        false,
        &mut call,
    );
    (preparation, call.0)
}

/// C014 K3 step 2 and C003 witness 4: after a read commits, an exact-basis
/// read naming the old parent is refused stale without reaching its
/// evaluator, so it has no observation and no charge. W9's "a stale basis is
/// refused before keys or capacity": the refusal precedes the key function
/// (coverage of the recorded reads, computed only in `dispose` from an
/// evaluation, so `calls == 0` shows it never ran) and settlement capacity
/// (the obstruction carries no decision coordinate, so the batch authority
/// has assigned it no member slot or reservation).
#[test]
fn stale_candidate_does_not_reach_evaluation() {
    let installed = installed();
    let mut state = state(atom(document(), b"hello"), None);
    let origin = basis(&state);
    let read = hello_read(&installed, &state, origin);
    let (preparation, calls) = prepare_counting(&installed, &read, &state, origin);
    assert_eq!(calls, 1, "a fresh read reaches its evaluator");
    let batch = vec![candidate(0, &state, &read, preparation)];
    let material = settle(&mut state, batch, 1);
    committed(&material.outcomes[0].1);

    let stale = hello_read(&installed, &state, origin);
    let current = basis_after(&state, &material.snapshot, 1);
    let (preparation, calls) = prepare_counting(&installed, &stale, &state, current);
    assert_eq!(calls, 0, "a stale read never reaches its evaluator");
    // Ruling C016 Table 66 tag 5: a stale refusal, before evaluation, with
    // no coordinate: the batch authority has assigned it no member slot.
    match preparation {
        EchoOperationPreparationV1::BoundedRead(prepared) => {
            assert_eq!(
                *prepared.arm(),
                EchoOperationBoundedReadArmV1::RefusedStale {
                    invocation_id: stale.invocation_id,
                    evaluation_basis_id: origin.identity(),
                }
            );
            assert!(prepared.observation().is_none());
        }
        other => panic!("a stale read is refused stale (tag 5), got {other:?}"),
    }
}

/// The scheduler's scope for a bounded-read Action is the synthetic scope of
/// C006, not a node the invocation names.
#[test]
fn settlement_scope_is_synthetic() {
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let read = hello_read(&installed, &state, basis(&state));
    assert_eq!(read.invocation.node, None);
    assert_eq!(
        read.settlement_scope(state.root().warp_id),
        Some(synthetic_scope(&state, &read))
    );
}

/// The verdict of `admitted` against `state`, decided by C014 K3.
fn disposition(
    installed: &InstalledEchoOperation,
    admitted: &AdmittedEchoOperationInvocation,
    state: &WorldlineState,
) -> bounded_read_commit::BoundedReadDisposition {
    use admitted_evaluator::AdmittedEvaluator as _;
    let program = installed.program.as_bounded_read().expect("a bounded read");
    let parent = admitted_evaluator::FrozenParent {
        state,
        basis: admitted.invocation.evaluation_basis,
        policy_id: crate::POLICY_ID_NO_POLICY_V0,
    };
    let ceilings = bounded_read_commit::effective_ceilings(program, admitted);
    let verdict = bounded_read_evaluator::BoundedReadEvaluator::new(program, ceilings)
        .evaluate(admitted, &parent);
    bounded_read_commit::dispose(installed, admitted, &parent, verdict)
}

/// C014 K3 step 6 and C003: a missing atom is a complete failed observation
/// with its `atom_absent` read, which the aperture covers (K1), so its
/// coverage evidence is empty. It is not committed.
#[test]
fn missing_atom_read_is_failed_with_its_evidence() {
    let installed = installed();
    let state = state(None, None);
    let first = key(&state, "first");
    let read = hello_read(&installed, &state, basis(&state));
    match disposition(&installed, &read, &state) {
        bounded_read_commit::BoundedReadDisposition::Failed {
            evaluation,
            uncovered,
        } => {
            assert_eq!(
                evaluation.reads,
                [bounded_read_evaluator::tests::absent(first)]
            );
            assert!(uncovered.is_empty());
        }
        other => panic!("expected a failed observation, got {other:?}"),
    }
}

/// The retained package with its admitted bound `U` replaced by `bound`,
/// which installation never admits (C008): the internal boundary of F5.
fn installed_with_bound(bound: u64) -> InstalledEchoOperation {
    let mut installed = installed();
    let EchoOperationProgram::BoundedRead(program) = &mut installed.program else {
        panic!("a bounded read");
    };
    *program = Arc::new((**program).clone().with_semantic_bound_for_test(bound));
    installed
}

/// The `ambyte-tariff/2` charge of the five-byte `hello` read that holds:
/// `(5 + 5) + 2 + 1` (spec Section 7.3), not computed by the code under test.
const HELLO_CHARGE: u64 = 13;

/// Spec F5 (Section 4.3; C005 Table 27 row 1; C007 Table 45): a complete run
/// whose charge exceeds the admitted `U` is `ChargeExceedsBound` with the
/// completed charge and `U`, and no observation, reads or proposal.
#[test]
fn charge_above_u_is_a_violation() {
    let installed = installed_with_bound(HELLO_CHARGE - 1);
    let state = state(atom(document(), b"hello"), None);
    let read = hello_read(&installed, &state, basis(&state));
    match disposition(&installed, &read, &state) {
        bounded_read_commit::BoundedReadDisposition::Violated(violation) => assert_eq!(
            violation,
            bounded_read_evaluator::BoundedReadViolation::ChargeExceedsBound {
                charge: HELLO_CHARGE,
                bound: HELLO_CHARGE - 1,
            }
        ),
        other => panic!("expected ChargeExceedsBound, got {other:?}"),
    }
}

/// The edge of F5: a charge equal to `U` is no violation; the read commits.
#[test]
fn charge_equal_to_u_is_not_a_violation() {
    let installed = installed_with_bound(HELLO_CHARGE);
    let state = state(atom(document(), b"hello"), None);
    let read = hello_read(&installed, &state, basis(&state));
    match disposition(&installed, &read, &state) {
        bounded_read_commit::BoundedReadDisposition::Commit { evaluation, .. } => {
            assert_eq!(evaluation.semantic_charge(), Some(HELLO_CHARGE));
        }
        other => panic!("expected a commit at C = U, got {other:?}"),
    }
}

/// C007 Table 45 (spec Section 4.3): a complete run whose semantic charge
/// meter overflows `u64` is `Violated(ChargeOverflow)`, not a commit and not
/// void. No package Echo admits can deliver `u64::MAX` bytes, so the test
/// takes the real evaluation of the `hello` read and sets its one delivered
/// length to `u64::MAX`: `READ_PER_BYTE * u64::MAX` cannot be represented.
#[test]
fn semantic_meter_overflow_is_charge_overflow() {
    use admitted_evaluator::{
        AdmittedEvaluator as _, CompletedEvaluation, EvaluationVerdict, ProgramResult,
    };
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let read = hello_read(&installed, &state, basis(&state));
    let program = installed.program.as_bounded_read().expect("a bounded read");
    let parent = admitted_evaluator::FrozenParent {
        state: &state,
        basis: read.invocation.evaluation_basis,
        policy_id: crate::POLICY_ID_NO_POLICY_V0,
    };
    let ceilings = bounded_read_commit::effective_ceilings(program, &read);
    let verdict = bounded_read_evaluator::BoundedReadEvaluator::new(program, ceilings)
        .evaluate(&read, &parent);
    let Ok(EvaluationVerdict::Complete(CompletedEvaluation {
        result: ProgramResult::BoundedRead(mut evaluation),
    })) = verdict
    else {
        panic!("the hello read completes, got {verdict:?}");
    };
    let [only] = evaluation.reads.as_mut_slice() else {
        panic!("the hello read records one read");
    };
    only.dependency = bounded_read_evaluator::ReadDependency::Present {
        delivered: u64::MAX,
    };
    let overflowed = Ok(EvaluationVerdict::Complete(CompletedEvaluation {
        result: ProgramResult::BoundedRead(evaluation),
    }));
    match bounded_read_commit::dispose(&installed, &read, &parent, overflowed) {
        bounded_read_commit::BoundedReadDisposition::Violated(violation) => assert_eq!(
            violation,
            bounded_read_evaluator::BoundedReadViolation::ChargeOverflow
        ),
        other => panic!("expected ChargeOverflow, got {other:?}"),
    }
}

/// C014 K3 step 4 (C007, "Aperture codes"): a read outside the accepted
/// aperture stops before the read, with no observation; it is not committed.
#[test]
fn aperture_miss_stops_before_the_read() {
    let installed = installed();
    let state = state(atom(document(), b"hello"), atom(document(), b"hello"));
    let first = key(&state, "first");
    let second = key(&state, "second");
    let read = admitted_on(
        &installed,
        basis(&state),
        input(first, document(), b"hello"),
        vec![second],
    );
    match disposition(&installed, &read, &state) {
        bounded_read_commit::BoundedReadDisposition::Obstructed(
            bounded_read_evaluator::BoundedReadObstruction::ReadOutsideAperture { address },
        ) => assert_eq!(address, first),
        other => panic!("expected the aperture stop, got {other:?}"),
    }
    // Ruling C016 Table 66 tag 8: the stop, with its input and aperture
    // digests and the address the read was about to take.
    let EchoOperationPreparationV1::BoundedRead(prepared) =
        prepare(&installed, &read, &state, basis(&state))
    else {
        panic!("an aperture stop must not prepare a commit");
    };
    let EchoOperationBoundedReadArmV1::ReadOutsideAperture {
        invocation_id,
        input_digest,
        aperture_digest,
        address,
        ..
    } = prepared.arm()
    else {
        panic!("the aperture stop is tag 8: {:?}", prepared.arm());
    };
    assert_eq!(*invocation_id, read.invocation_id);
    assert_eq!(*address, first);
    assert_eq!(
        *input_digest,
        action_record::operation_input_digest(
            read.invocation
                .application_input_bytes()
                .unwrap_or_default()
        )
    );
    assert_eq!(*aperture_digest, action_record::aperture_digest(&[second]));
    assert!(
        prepared.observation().is_none(),
        "an aperture stop has no observation"
    );
}

fn recorded(address: NodeKey) -> bounded_read_evaluator::RecordedRead {
    bounded_read_evaluator::tests::present(address, 5)
}

/// C014 K1 with K2: coverage is by declared `(warp, node)` pair.
#[test]
fn coverage_is_by_declared_warp_and_node() {
    let node = crate::make_node_id("first");
    let declared = NodeKey {
        warp_id: crate::make_warp_id("declared"),
        local_id: node,
    };
    let other_warp = NodeKey {
        warp_id: crate::make_warp_id("other"),
        local_id: node,
    };
    let aperture = [declared];
    // A declared pair is covered.
    assert!(bounded_read_commit::covers(&aperture, &recorded(declared)));
    // The same node id under another warp is not.
    assert!(!bounded_read_commit::covers(
        &aperture,
        &recorded(other_warp)
    ));
    // `atom_absent` is covered by the same rule.
    assert!(bounded_read_commit::covers(
        &aperture,
        &bounded_read_evaluator::tests::absent(declared)
    ));
    assert!(!bounded_read_commit::covers(
        &aperture,
        &bounded_read_evaluator::tests::absent(other_warp)
    ));
    // Only the declaration covers: an empty one, which a root slot key does
    // not extend, covers nothing.
    assert!(!bounded_read_commit::covers(&[], &recorded(declared)));
}

/// Records how often preparation called the production evaluator and the
/// bounded-read violation it last reported, if any.
#[derive(Default)]
struct CapturingCall {
    calls: usize,
    violation: Option<bounded_read_evaluator::BoundedReadViolation>,
}

impl admitted_evaluator::EvaluationCall for CapturingCall {
    fn call(
        &mut self,
        evaluator: &dyn admitted_evaluator::AdmittedEvaluator,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &admitted_evaluator::FrozenParent<'_>,
    ) -> Result<admitted_evaluator::EvaluationVerdict, admitted_evaluator::InfrastructureFault>
    {
        let verdict = admitted_evaluator::ProductionCall.call(evaluator, admitted, parent);
        self.calls += 1;
        self.violation = match &verdict {
            Ok(admitted_evaluator::EvaluationVerdict::Violated(
                admitted_evaluator::InvariantDiagnostic::BoundedRead(violation),
            )) => Some(violation.clone()),
            _ => None,
        };
        verdict
    }
}

/// C009 "Evaluation" and Table 61 row B, at production preparation (C014 K3
/// step 4): a fresh read admitted under a grant whose `capabilities` is `[]`
/// reaches the production evaluator, which reports
/// `CapabilityNotGranted(ReadAtoms)`; preparation classifies it as a
/// violation and prepares no commit. Its settlement, the O10 abort with
/// `RefusedViolation`, is flyingrobots/echo#1087.
#[test]
fn read_without_capability_is_a_violation_at_preparation() {
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let read = hello_read(&installed, &state, basis(&state))
        .holding(bounded_read_evaluator::tests::grant_b());
    let mut call = CapturingCall::default();
    let preparation = prepare_operation_through_v1(
        Some(&installed),
        read.clone(),
        basis(&state),
        &state,
        crate::POLICY_ID_NO_POLICY_V0,
        &read.evaluation_authority,
        false,
        &mut call,
    );
    let capability_violation = bounded_read_evaluator::BoundedReadViolation::CapabilityNotGranted {
        capability: bounded_read::ReadCapability::ReadAtoms,
    };
    assert_eq!(call.calls, 1, "the fresh read reaches its evaluator");
    assert_eq!(
        call.violation,
        Some(capability_violation.clone()),
        "the production evaluator reports CapabilityNotGranted(ReadAtoms)"
    );
    if let EchoOperationPreparationV1::Prepared(prepared) = preparation {
        panic!("a read without the capability must not prepare a commit: {prepared:?}");
    }
    match disposition(&installed, &read, &state) {
        bounded_read_commit::BoundedReadDisposition::Violated(violation) => {
            assert_eq!(violation, capability_violation);
        }
        other => panic!("expected a violation, got {other:?}"),
    }
}

/// Admits `read`'s recorded bytes through the Action route's one admission
/// function, under the grant its context was built with, on the writer
/// head's worldline.
fn admit_read(
    installed: &InstalledEchoOperation,
    read: &AdmittedEchoOperationInvocation,
) -> Result<EchoOperationActionAdmissionV1, EchoOperationInvocationAdmissionError> {
    admit_action_invocation_v1(
        Some(installed),
        read.admission_policy,
        &read.canonical_invocation_bytes,
        EchoOperationEvaluationAuthorityV1::new(),
        Some(BoundedReadAdmissionAuthorityV1 {
            grant: read.bounded_read_grant(),
            worldline: read.evaluation_basis().writer_head().worldline_id,
        }),
    )
}

/// flyingrobots/echo#1081: the Action route admits the retained read, and
/// its evidence is the record the test context builds: the same admission
/// id, the grant's canonical bytes and the grant digest (C009 "Admission";
/// C016 Table 65).
#[test]
fn action_admission_admits_the_bounded_read() {
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    // The frozen application basis is the authored selection (C016 N10).
    let on = basis_with_value(&installed, &state, key(&state, "first").local_id.0);
    let read = hello_read(&installed, &state, on);
    let Ok(EchoOperationActionAdmissionV1::Admitted(admitted)) = admit_read(&installed, &read)
    else {
        panic!("the read is admitted");
    };
    assert_eq!(admitted.admission_id(), read.admission_id());
    let grant = read.bounded_read_grant().expect("a grant").clone();
    assert_eq!(
        admitted.bounded_read_grant_bytes(),
        Some(grant.to_canonical_bytes())
    );
    assert_eq!(admitted.bounded_read_grant_digest(), Some(grant.identity()));
}

/// C006, with the evidence WAL recovery inspects: the shared derivation
/// gives the scope live settlement used, from the retained canonical bytes
/// and the worldline's root warp.
#[test]
fn recovery_derives_the_live_scope() {
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let read = hello_read(&installed, &state, basis(&state));
    let evidence = inspect_action_invocation_v1(&read.canonical_invocation_bytes)
        .expect("a bounded read's retained invocation is inspectable");
    let root = state.root().warp_id;
    assert_eq!(evidence.scope(root), read.settlement_scope(root));
    assert_eq!(evidence.scope(root), Some(synthetic_scope(&state, &read)));
    // Another worldline root gives another scope, so an altered head whose
    // worldline has another root is refused.
    let other = crate::make_warp_id("other-root");
    assert_ne!(evidence.scope(other), evidence.scope(root));
    // An altered invocation has another identity, so another scope.
    let altered = admitted_on(
        &installed,
        basis(&state),
        input(key(&state, "first"), document(), b"other"),
        vec![key(&state, "first")],
    );
    let altered = inspect_action_invocation_v1(&altered.canonical_invocation_bytes).unwrap();
    assert_ne!(altered.scope(root), evidence.scope(root));
}

/// C006: the synthetic scope may equal a real node's key; it is never
/// dereferenced, and it enters no footprint, so it cannot make two reads
/// or a read and a writer conflict (C014 K6).
#[test]
fn synthetic_scope_is_not_dereferenced() {
    let installed = installed();
    let plain = state(atom(document(), b"hello"), None);
    let read = hello_read(&installed, &plain, basis(&plain));
    let scope = synthetic_scope(&plain, &read);
    // A state where a real node has exactly the synthetic scope's key.
    let mut store = crate::GraphStore::default();
    for (id, value) in [
        (crate::make_node_id("first"), atom(document(), b"hello")),
        (scope.local_id, None),
    ] {
        store.insert_node(
            id,
            NodeRecord {
                ty: crate::make_type_id("node"),
            },
        );
        store.set_node_attachment(id, value);
    }
    let colliding = WorldlineState::from_root_store(store, crate::make_node_id("first")).unwrap();
    assert_eq!(colliding.root().warp_id, scope.warp_id);
    assert!(colliding
        .store(&scope.warp_id)
        .and_then(|store| store.node(&scope.local_id))
        .is_some());
    let EchoOperationPreparationV1::Prepared(prepared) =
        prepare(&installed, &read, &colliding, basis(&plain))
    else {
        panic!("the read prepares beside a colliding node");
    };
    assert_eq!(prepared.scope, scope);
    assert_eq!(*prepared.actual_footprint(), Footprint::default());
    let evaluation = prepared.bounded_read_evaluation().unwrap();
    assert!(evaluation.reads.iter().all(|read| read.address != scope));
}

/// The committed receipt of one fresh read of `first`, and its invocation
/// bytes, as live settlement produces them.
fn committed_read() -> (InstalledEchoOperation, EchoOperationReceiptV1, Vec<u8>) {
    let installed = installed();
    let mut state = state(atom(document(), b"hello"), None);
    // The application-basis schema admission requires: the installed one.
    let fixture = basis(&state);
    let on = EchoOperationEvaluationBasisV1::new(
        fixture.writer_head(),
        fixture.worldline_tick(),
        None,
        state.state_root(),
        fixture.commit_id(),
        EchoOperationApplicationBasisV1::new(installed.application_basis_schema_identity, [11; 32]),
    );
    let read = hello_read(&installed, &state, on);
    let preparation = prepare(&installed, &read, &state, on);
    let batch = vec![candidate(0, &state, &read, preparation)];
    let material = settle(&mut state, batch, 1);
    let receipt = committed(&material.outcomes[0].1).clone();
    (installed, receipt, read.canonical_invocation_bytes)
}

/// WAL log validation accepts the receipt a live bounded read commits: no
/// projection, no application result, and the invocation's canonical input.
#[test]
fn log_validation_accepts_a_committed_read() {
    let (installed, receipt, bytes) = committed_read();
    validate_receipt_application_result_v1(&receipt, &installed, &bytes)
        .expect("a committed bounded read's result shape is valid");
    validate_receipt_installation_v1(&receipt, &installed)
        .expect("a committed bounded read matches its installation");
}

/// The read runs under the effective operational limits: the minimum, on
/// each axis, of the installed ceilings and the delegated budget (the rule
/// effect programs use, `edict_effects/frame.rs`). The committed read's
/// consumed budget fits its delegation.
#[test]
fn committed_read_consumes_within_its_delegation() {
    let (_, receipt, _) = committed_read();
    assert!(receipt
        .consumed_budget
        .fits_within(receipt.delegated_budget));
}

/// The disposition of the read of `first` under the delegation
/// (`steps`, `read_bytes`), and whether preparation carries it as void.
fn delegated_read(
    steps: u64,
    read_bytes: u64,
) -> (bounded_read_commit::BoundedReadDisposition, bool) {
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let mut read = admitted_on(
        &installed,
        basis(&state),
        input(first, document(), b"hello"),
        vec![first],
    );
    read.invocation.delegated_budget = EchoOperationBudgetV1::new(steps, read_bytes, 0);
    // C014 K3 steps 4 and 6: a void attempt is carried forward unsettled,
    // with no observation and no record; it is not the interim refusal.
    let void = match prepare(&installed, &read, &state, basis(&state)) {
        EchoOperationPreparationV1::Void(_) => true,
        EchoOperationPreparationV1::Prepared(_) => false,
        other => panic!("a delegated read prepares or is void, got {other:?}"),
    };
    (disposition(&installed, &read, &state), void)
}

/// The retained read of `hello` takes 67 steps and delivers 5 bytes
/// (`admitted_success_consumes_the_derived_figures`). Exactly that
/// delegation completes it.
#[test]
fn exact_delegation_completes_the_read() {
    let (disposition, void) = delegated_read(67, 5);
    assert!(matches!(
        disposition,
        bounded_read_commit::BoundedReadDisposition::Commit { .. }
    ));
    assert!(!void);
}

/// Under-delegated steps, ample bytes: a void attempt at the step limit
/// (C005 Table 27 row 3; C007 M7), not committed.
#[test]
fn under_delegated_steps_are_void() {
    let (disposition, void) = delegated_read(66, M);
    assert!(
        matches!(
            disposition,
            bounded_read_commit::BoundedReadDisposition::Void(
                bounded_read_evaluator::OperationalLimit::Steps
            )
        ),
        "{disposition:?}"
    );
    assert!(void);
}

/// Ample steps, under-delegated read bytes: a void attempt at the read-byte
/// limit, not committed.
#[test]
fn under_delegated_read_bytes_are_void() {
    let (disposition, void) = delegated_read(67, 4);
    assert!(
        matches!(
            disposition,
            bounded_read_commit::BoundedReadDisposition::Void(
                bounded_read_evaluator::OperationalLimit::ReadBytes
            )
        ),
        "{disposition:?}"
    );
    assert!(void);
}

/// WAL log validation's scope predicate, on the entry live settlement
/// recorded: accepted as recorded; refused for an altered invocation or an
/// inconsistent scope hash; and, per C006's clarification, accepted for a
/// scope on another warp with a matching hash, since only parent-state
/// validation checks `R`.
#[test]
fn log_scope_predicate_attests_the_invocation_not_the_root() {
    let installed = installed();
    let mut state = state(atom(document(), b"hello"), None);
    let on = basis(&state);
    let read = hello_read(&installed, &state, on);
    let preparation = prepare(&installed, &read, &state, on);
    let batch = vec![candidate(0, &state, &read, preparation)];
    let material = settle(&mut state, batch, 1);
    let entry = material.tick_receipt.entries()[0];
    let evidence = inspect_action_invocation_v1(&read.canonical_invocation_bytes).unwrap();
    assert!(log_action_scope_attested_v1(&evidence, &entry));

    let first = key(&state, "first");
    let altered = admitted_on(
        &installed,
        on,
        input(first, document(), b"other"),
        vec![first],
    );
    let altered = inspect_action_invocation_v1(&altered.canonical_invocation_bytes).unwrap();
    assert!(!log_action_scope_attested_v1(&altered, &entry));

    let mut bad_hash = entry;
    bad_hash.scope_hash = [0; 32];
    assert!(!log_action_scope_attested_v1(&evidence, &bad_hash));

    let mut other_root = entry;
    other_root.scope.warp_id = crate::make_warp_id("other-root");
    other_root.scope_hash = crate::scope_hash(&other_root.rule_id, &other_root.scope);
    assert!(log_action_scope_attested_v1(&evidence, &other_root));
}

const HOST_SOURCE: &str = include_str!("../trusted_runtime_host.rs");

/// Public admission admits the bounded-read kind (flyingrobots/echo#1081),
/// so no build carries a seam that admits a read another way: the host has
/// one admission call for every Action, and recovery re-admits through the
/// same function with the durably recorded grant.
#[test]
fn bounded_read_admission_has_no_seam() {
    for seam in [
        "open_bounded_read_admission_for_test",
        "bounded_read_admission_open_for_test",
        "ActionAdmissionUse",
        "admit_action_invocation_for_v1",
    ] {
        assert!(!HOST_SOURCE.contains(seam), "{seam} must not exist");
    }
}

/// The fixture's basis carrying the application basis `value` under the
/// installed schema.
fn basis_with_value(
    installed: &InstalledEchoOperation,
    state: &WorldlineState,
    value: Hash,
) -> EchoOperationEvaluationBasisV1 {
    let fixture = basis(state);
    EchoOperationEvaluationBasisV1::new(
        fixture.writer_head(),
        fixture.worldline_tick(),
        None,
        state.state_root(),
        fixture.commit_id(),
        EchoOperationApplicationBasisV1::new(installed.application_basis_schema_identity, value),
    )
}

/// Ruling C016 N10 (counsel's witness): the application basis is the
/// authored selection, `address.nodeId` for the retained package, so an
/// input field outside the projection does not change it.
#[test]
fn basis_selection_ignores_unprojected_fields() {
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let on = basis_with_value(&installed, &state, first.local_id.0);
    let one = admitted_on(
        &installed,
        on,
        input(first, document(), b"hello"),
        vec![first],
    );
    let two = admitted_on(
        &installed,
        on,
        input(first, document(), b"other"),
        vec![first],
    );
    let selected = |read: &AdmittedEchoOperationInvocation| {
        recorded_application_basis(&installed, &read.invocation, &state).unwrap()
    };
    assert_eq!(selected(&one), selected(&two));
    assert_eq!(selected(&one), on.application_basis());
}

/// Ruling C016 N10: a changed projected field against a fixed frozen basis
/// is the stale-basis refusal at admission, and reopening a record of it
/// gives the same verdict.
#[test]
fn changed_projected_field_is_refused_stale() {
    let installed = installed();
    let state = state(atom(document(), b"hello"), atom(document(), b"hello"));
    let first = key(&state, "first");
    let second = key(&state, "second");
    // Frozen at `first`, but the input now names `second`.
    let on = basis_with_value(&installed, &state, first.local_id.0);
    let read = admitted_on(
        &installed,
        on,
        input(second, document(), b"hello"),
        vec![second],
    );
    let error =
        admit_read(&installed, &read).expect_err("the selected basis differs from the frozen one");
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::BasisMismatch
    );
    assert_eq!(
        action_application_basis_matches_state_v1(
            &installed,
            &read.canonical_invocation_bytes,
            &state
        )
        .ok(),
        Some(false)
    );
}

/// Ruling C016 N10: the selected basis is the projected field's 32 bytes. A
/// record whose `address.nodeId` is not a 32-byte identity selects none and
/// is refused at admission as a malformed invocation record. The invocation
/// decoder accepts it, because it does not check the input against the
/// package's input type; selection is where it is refused.
#[test]
fn short_projected_field_is_a_malformed_record() {
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let short = encode_canonical_cbor_v1(&map_value([
        (
            "address",
            map_value([
                ("nodeId", CanonicalValueV1::Bytes(vec![7; 31])),
                ("typeId", CanonicalValueV1::Bytes(document().0.to_vec())),
                ("warpId", CanonicalValueV1::Bytes(first.warp_id.0.to_vec())),
            ]),
        ),
        ("expected", CanonicalValueV1::Bytes(b"hello".to_vec())),
    ]))
    .unwrap();
    let on = basis_with_value(&installed, &state, first.local_id.0);
    let read = admitted_on(&installed, on, short, vec![first]);
    // The decoder accepts the record.
    EchoOperationInvocation::from_canonical_bytes(&read.canonical_invocation_bytes)
        .expect("the invocation decoder does not check the input's type");
    let error = admit_read(&installed, &read).expect_err("a 31-byte node id selects no basis");
    // Ruling C016: malformed application input, the kind admission gives it
    // today, and not `BasisMismatch`.
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch
    );
    assert!(!error.is_void());
    // Recovery gives the same refusal, not a mismatch verdict.
    assert_eq!(
        action_application_basis_matches_state_v1(
            &installed,
            &read.canonical_invocation_bytes,
            &state
        )
        .map_err(|error| error.kind()),
        Err(EchoOperationInvocationAdmissionErrorKind::ApplicationInputMismatch)
    );
}

/// The retained package installed under host ceilings of `steps` steps.
fn installed_with_steps(steps: u64) -> InstalledEchoOperation {
    let bytes = super::bounded_read_evaluator::tests::package_bytes();
    let target: [u8; 32] =
        hex::decode("2e2494121aecf5e6a2d920f5fb85408825d394765fad41484c416397c920fb04")
            .unwrap()
            .try_into()
            .unwrap();
    let ceilings =
        EchoOperationBoundedReadCeilingsV1::new(steps, u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    let policy = EchoOperationAdmissionPolicy::exact(
        echo_operation_package_id_v1(&bytes).as_hash(),
        super::bounded_read_evaluator::tests::COORDINATE,
        profile_digest("echo.operation.authority.explicit-read-view/v1"),
        EchoOperationBudgetV1::new(u64::MAX, u64::MAX, u64::MAX),
    )
    .with_bounded_read_host_policy(
        EchoOperationBoundedReadHostPolicyV1::new([target], ceilings).unwrap(),
    );
    installed_from_admitted(admit_operation_package(&policy, bytes).expect("installs"))
}

/// Ruling C016: a selection interrupted by an operational limit is void,
/// never a refusal, in recovery. At admission the operational check of
/// static admission runs first (N10 "Checks before the recorded one"): a
/// host ceiling of one step is below `R`'s 67 steps, so admission refuses
/// it as `StepsShortfall` (N7 code 2) before the selection could start.
#[test]
fn interrupted_basis_selection_is_void() {
    let installed = installed_with_steps(1);
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let on = basis_with_value(&installed, &state, first.local_id.0);
    let read = admitted_on(
        &installed,
        on,
        input(first, document(), b"hello"),
        vec![first],
    );
    let error = admit_read(&installed, &read).expect_err("one step is below R");
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::OperationalRequirementExceeded {
            reason: EchoOperationOperationalRequirementReasonV1::StepsShortfall,
        }
    );
    let recovered = action_application_basis_matches_state_v1(
        &installed,
        &read.canonical_invocation_bytes,
        &state,
    );
    assert!(
        recovered
            .as_ref()
            .is_err_and(EchoOperationInvocationAdmissionError::is_void),
        "{recovered:?}"
    );
}

/// Ruling C016: a valid selection that differs from the frozen basis is
/// `BasisMismatch`, never void, and recovery's verdict is a mismatch.
#[test]
fn unequal_selection_is_basis_mismatch() {
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let first = key(&state, "first");
    let on = basis_with_value(&installed, &state, [3; 32]);
    let read = admitted_on(
        &installed,
        on,
        input(first, document(), b"hello"),
        vec![first],
    );
    let error =
        admit_read(&installed, &read).expect_err("the selection differs from the frozen basis");
    assert_eq!(
        error.kind(),
        EchoOperationInvocationAdmissionErrorKind::BasisMismatch
    );
    assert!(!error.is_void());
    assert_eq!(
        action_application_basis_matches_state_v1(
            &installed,
            &read.canonical_invocation_bytes,
            &state
        )
        .ok(),
        Some(false)
    );
}

/// An under-delegated read of the retained fixture on `state`: void at step 4.
fn void_read(
    installed: &InstalledEchoOperation,
    state: &WorldlineState,
) -> AdmittedEchoOperationInvocation {
    let mut read = hello_read(installed, state, basis(state));
    read.invocation.delegated_budget = EchoOperationBudgetV1::new(1, 1, 0);
    read
}

/// C014 K3 step 6 and C003 Table 22: a void candidate beside a committing
/// peer is carried forward unsettled. Settlement decides only the peer, which
/// commits; the void candidate has no outcome and no receipt entry, so its
/// intent stays pending.
#[test]
fn void_candidate_beside_a_committing_peer_stays_pending() {
    let installed = installed();
    let mut state = state(atom(document(), b"hello"), None);
    let on = basis(&state);
    let void = void_read(&installed, &state);
    let read = hello_read(&installed, &state, on);
    let batch = vec![
        candidate(0, &state, &void, prepare(&installed, &void, &state, on)),
        candidate(1, &state, &read, prepare(&installed, &read, &state, on)),
    ];
    let (settled, carried) = settlement::carry_void_forward_v1(batch);
    assert_eq!(
        carried,
        vec![([110; 32], EchoOperationVoidCauseV1::OperationalLimit)],
        "the void attempt is carried with its cause"
    );
    assert_eq!(settled.len(), 1);
    let material = settle(&mut state, settled, 1);
    assert_eq!(material.outcomes.len(), 1);
    assert_eq!(
        material.outcomes[0].0, [101; 32],
        "only the peer is decided"
    );
    committed(&material.outcomes[0].1);
    assert_eq!(material.tick_receipt.entries().len(), 1);
}

/// C003 Table 22, "Void only": a unit whose only candidate is void has
/// nothing to settle, so the scheduler makes no commit (no patch; neither the
/// parent nor the frontier position advances). Settlement refuses a void
/// candidate outright, so one can never reach a commit.
#[test]
fn void_only_unit_settles_nothing() {
    let installed = installed();
    let mut state = state(atom(document(), b"hello"), None);
    let on = basis(&state);
    let void = void_read(&installed, &state);
    let preparation = prepare(&installed, &void, &state, on);
    let (settled, carried) =
        settlement::carry_void_forward_v1(vec![candidate(0, &state, &void, preparation.clone())]);
    assert!(settled.is_empty(), "nothing is settled");
    assert_eq!(
        carried,
        vec![([110; 32], EchoOperationVoidCauseV1::OperationalLimit)]
    );

    let writer_head = head(&state);
    let state_root_before = state.state_root();
    let refused = settlement::settle_action_batch_v1(
        vec![candidate(0, &state, &void, preparation)],
        writer_head,
        &mut state,
        &mut crate::tick_patch::StateJournal::default(),
        state_root_before,
        GlobalTick::from_raw(1),
        crate::POLICY_ID_NO_POLICY_V0,
        true,
    );
    assert!(matches!(
        refused,
        Err(EchoOperationCommitErrorV1::VoidCandidateSettled)
    ));
    assert_eq!(state.state_root(), state_root_before);
}

/// V4's rejection vector (ruling C016 Table 70): a recorded stale refusal
/// whose claimed basis holds at its deciding parent is refused; one whose
/// basis differs only in the frontier tick, or only in the state root, is
/// valid (C016 "Required outcomes").
#[test]
fn stale_refusal_predicate_compares_the_whole_basis() {
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let claimed = basis(&state);
    let read = hello_read(&installed, &state, claimed);
    let recorded = EchoOperationBoundedReadArmV1::RefusedStale {
        invocation_id: read.invocation_id,
        evaluation_basis_id: claimed.identity(),
    };
    let grants = BTreeMap::new();
    let check = |deciding: EchoOperationEvaluationBasisV1| {
        action_record::validate_bounded_read_arm(
            &recorded,
            &installed,
            &read.canonical_invocation_bytes,
            deciding,
            &state,
            crate::POLICY_ID_NO_POLICY_V0,
            RecordedBoundedReadGrantsV1 {
                grants: &grants,
                attempt_position: 0,
                worldline: claimed.writer_head().worldline_id,
            },
        )
    };
    assert_eq!(
        check(claimed),
        Err(action_record::RecordError(
            "V4: a stale refusal's basis holds at its parent"
        ))
    );
    let later_tick = EchoOperationEvaluationBasisV1::new(
        claimed.writer_head(),
        WorldlineTick::from_raw(claimed.worldline_tick().as_u64() + 1),
        claimed.commit_global_tick(),
        claimed.state_root(),
        claimed.commit_id(),
        claimed.application_basis(),
    );
    assert_eq!(check(later_tick), Ok(None));
    let other_root = EchoOperationEvaluationBasisV1::new(
        claimed.writer_head(),
        claimed.worldline_tick(),
        claimed.commit_global_tick(),
        [0x5a; 32],
        claimed.commit_id(),
        claimed.application_basis(),
    );
    assert_eq!(check(other_root), Ok(None));
}

/// A port that delivers more than `M` bytes (Table 14).
struct OverDelivering(Vec<u8>);

impl bounded_read_evaluator::AtomStore for OverDelivering {
    fn atom(
        &self,
        _: NodeKey,
        _: TypeId,
        _: u64,
    ) -> Result<&[u8], crate::edict_read::ReadObstruction> {
        Ok(&self.0)
    }
}

/// An evaluation step that runs the production evaluator over `port` instead
/// of the frozen parent: the public host cannot substitute the atom port, so
/// a genuine over-delivering adapter is built at this boundary.
struct OverDeliveringCall<'a> {
    program: &'a EchoOperationBoundedReadProgramV1,
    port: &'a OverDelivering,
}

impl admitted_evaluator::EvaluationCall for OverDeliveringCall<'_> {
    fn call(
        &mut self,
        _: &dyn admitted_evaluator::AdmittedEvaluator,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &admitted_evaluator::FrozenParent<'_>,
    ) -> Result<admitted_evaluator::EvaluationVerdict, admitted_evaluator::InfrastructureFault>
    {
        use admitted_evaluator::AdmittedEvaluator as _;
        bounded_read_evaluator::BoundedReadEvaluator::reading(
            self.program,
            bounded_read_commit::effective_ceilings(self.program, admitted),
            self.port,
        )
        .evaluate(admitted, parent)
    }
}

/// The observation of a read that would have committed: `Prepared`, and
/// nothing else.
fn prepared_observation(preparation: &EchoOperationPreparationV1) -> Vec<u8> {
    let EchoOperationPreparationV1::Prepared(prepared) = preparation else {
        panic!("the peer would have committed: {preparation:?}");
    };
    prepared
        .bounded_read_evaluation()
        .and_then(|evaluation| evaluation.observation().ok())
        .expect("an evaluated read")
        .encode()
}

/// The observation of a language-failed read: `BoundedRead` with `Failed`,
/// and nothing else.
fn failed_observation(preparation: &EchoOperationPreparationV1) -> Vec<u8> {
    let EchoOperationPreparationV1::BoundedRead(prepared) = preparation else {
        panic!("the peer failed: {preparation:?}");
    };
    let EchoOperationBoundedReadArmV1::Failed { observation, .. } = &prepared.arm else {
        panic!("the peer failed its read: {:?}", prepared.arm);
    };
    observation.clone()
}

/// C016 N9 (O10 witness) and Table 67, at settlement: a genuine
/// over-delivering adapter makes the read `Violated(AdapterExceededBound)`
/// with no reads, so no observation and no charge exist; its unit aborts. A
/// would-be success and a language-failed peer stay pending with their
/// observations, whatever order the unit is decided in (the violator first,
/// in the middle, last); nothing commits, and the parent state is unchanged.
#[test]
fn over_delivering_adapter_aborts_the_unit() {
    for violator_at in 0..3_u8 {
        let installed = installed();
        let program = installed.program.as_bounded_read().expect("a bounded read");
        let mut state = state(atom(document(), b"hello"), atom(document(), b"hello"));
        let on = basis(&state);
        let first = key(&state, "first");
        let second = key(&state, "second");
        let port = OverDelivering(vec![b'a'; usize::try_from(M + 1).unwrap()]);

        let violator = hello_read(&installed, &state, on);
        let violated = prepare_operation_through_v1(
            Some(&installed),
            violator.clone(),
            on,
            &state,
            crate::POLICY_ID_NO_POLICY_V0,
            &violator.evaluation_authority,
            false,
            &mut OverDeliveringCall {
                program,
                port: &port,
            },
        );
        // C016 N2 rule 6: the read's site (Appendix A.1: site 1) and BLAKE3
        // over the domain, the delivered length and the bytes.
        let mut breach = blake3::Hasher::new();
        breach.update(b"echo:adapter-breach:v1\0");
        breach.update(&(M + 1).to_le_bytes());
        breach.update(&port.0);
        let expected_violation = EchoOperationViolationV1::AdapterExceededBound {
            site: 1,
            maximum: M,
            address: first,
            delivered: M + 1,
            breach_hash: breach.finalize().into(),
        };
        let EchoOperationPreparationV1::Violated(violator_preparation) = &violated else {
            panic!("an over-delivering adapter is a violation: {violated:?}");
        };
        assert_eq!(violator_preparation.violation(), &expected_violation);

        let failing = admitted_on(
            &installed,
            on,
            input(first, document(), b"world"),
            vec![first],
        );
        let failed = prepare(&installed, &failing, &state, on);
        let succeeding = admitted_on(
            &installed,
            on,
            input(second, document(), b"hello"),
            vec![second],
        );
        let succeeds = prepare(&installed, &succeeding, &state, on);
        let expected_failed = failed_observation(&failed);
        let expected_succeeds = prepared_observation(&succeeds);

        let mut members = vec![
            (failing, failed, "failed"),
            (succeeding, succeeds, "succeeds"),
        ];
        members.insert(usize::from(violator_at), (violator, violated, "violator"));
        let candidates = members
            .iter()
            .zip(0_u8..)
            .map(|((admitted, preparation, _), ordinal)| {
                candidate(ordinal, &state, admitted, preparation.clone())
            })
            .collect::<Vec<_>>();
        let root_before = state.state_root();
        let settled = settlement::settle_action_batch_v1(
            candidates,
            head(&state),
            &mut state,
            &mut crate::tick_patch::StateJournal::default(),
            root_before,
            GlobalTick::from_raw(1),
            crate::POLICY_ID_NO_POLICY_V0,
            true,
        )
        .expect("the batch settles");
        let EchoOperationActionBatchSettlementV1::NoCommit(decisions) = settled else {
            panic!("a unit with a violator makes no commit");
        };
        assert_eq!(state.state_root(), root_before, "no patch");
        assert_eq!(
            state.current_tick(),
            WorldlineTick::ZERO,
            "no frontier advance"
        );
        assert_eq!(decisions.len(), 3);
        for ((_, _, label), (_, _, decision)) in members.iter().zip(&decisions) {
            match (*label, decision) {
                ("violator", EchoOperationNoCommitDecisionV1::Violated(violation)) => {
                    assert_eq!(violation.violation(), &expected_violation);
                    assert!(!decision.is_pending(), "a violator is terminal");
                }
                (
                    "failed",
                    EchoOperationNoCommitDecisionV1::Pending(
                        action_record::PendingArmV1::AbortedAmbyte {
                            observation,
                            coverage,
                            ..
                        },
                    ),
                ) => {
                    assert_eq!(observation, &expected_failed);
                    assert!(coverage.is_empty());
                    assert!(decision.is_pending());
                }
                (
                    "succeeds",
                    EchoOperationNoCommitDecisionV1::Pending(
                        action_record::PendingArmV1::AbortedAmbyte {
                            observation,
                            coverage,
                            ..
                        },
                    ),
                ) => {
                    assert_eq!(observation, &expected_succeeds);
                    assert!(coverage.is_empty());
                    assert!(decision.is_pending());
                }
                (label, _) => panic!("{label} has the wrong arm (violator at {violator_at})"),
            }
        }
    }
}

/// C016 N3 and C004 S4 (`OAP:709`): every violator of an aborted unit is
/// terminal `RefusedViolation`, not only the first. Two reads under a grant
/// without `ReadAtoms` and one read that would have committed: both
/// violators are refused with `CapabilityNotGranted(ReadAtoms)`, and the
/// third stays pending with its observation.
#[test]
fn every_violator_is_refused() {
    let installed = installed();
    let mut state = state(atom(document(), b"hello"), atom(document(), b"hello"));
    let on = basis(&state);
    let first = key(&state, "first");
    let second = key(&state, "second");
    let lacking = |node: NodeKey| {
        admitted_on(
            &installed,
            on,
            input(node, document(), b"hello"),
            vec![node],
        )
        .holding(bounded_read_evaluator::tests::grant_b())
    };
    let reads = [lacking(first), lacking(second)];
    let peer = hello_read(&installed, &state, on);
    let peer_preparation = prepare(&installed, &peer, &state, on);
    let expected_observation = prepared_observation(&peer_preparation);
    let mut candidates = reads
        .iter()
        .zip(0_u8..)
        .map(|(read, ordinal)| {
            candidate(ordinal, &state, read, prepare(&installed, read, &state, on))
        })
        .collect::<Vec<_>>();
    candidates.push(candidate(2, &state, &peer, peer_preparation));
    let root_before = state.state_root();
    let settled = settlement::settle_action_batch_v1(
        candidates,
        head(&state),
        &mut state,
        &mut crate::tick_patch::StateJournal::default(),
        root_before,
        GlobalTick::from_raw(1),
        crate::POLICY_ID_NO_POLICY_V0,
        true,
    )
    .expect("the batch settles");
    let EchoOperationActionBatchSettlementV1::NoCommit(decisions) = settled else {
        panic!("a unit with violators makes no commit");
    };
    assert_eq!(state.state_root(), root_before);
    assert_eq!(state.current_tick(), WorldlineTick::ZERO);
    let capability = EchoOperationViolationV1::CapabilityNotGranted {
        capability: EchoOperationViolationCapabilityV1::ReadAtoms,
    };
    for (_, _, decision) in &decisions[..2] {
        let EchoOperationNoCommitDecisionV1::Violated(violation) = decision else {
            panic!("every violator is refused");
        };
        assert_eq!(violation.violation(), &capability);
        assert!(!decision.is_pending());
    }
    let (_, _, peer_decision) = &decisions[2];
    let EchoOperationNoCommitDecisionV1::Pending(action_record::PendingArmV1::AbortedAmbyte {
        observation,
        ..
    }) = peer_decision
    else {
        panic!("the would-be success stays pending");
    };
    assert_eq!(observation, &expected_observation);
}

/// C016 N2 rule 3: an under-delegated read is void for an operational limit
/// (tag 0 cause 1); a transient host allocation failure is an infrastructure
/// interruption (cause 2). The byte each writes is the record's cause.
#[test]
fn void_cause_follows_the_limit_reached() {
    use bounded_read_evaluator::OperationalLimit as Limit;
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let void = void_read(&installed, &state);
    assert!(matches!(
        prepare(&installed, &void, &state, basis(&state)),
        EchoOperationPreparationV1::Void(EchoOperationVoidCauseV1::OperationalLimit)
    ));
    for limit in [
        Limit::Steps,
        Limit::AllocatedBytes,
        Limit::OutputBytes,
        Limit::Reads,
        Limit::ReadBytes,
    ] {
        assert_eq!(EchoOperationVoidCauseV1::of(limit).code(), 1, "{limit:?}");
    }
    assert_eq!(
        EchoOperationVoidCauseV1::of(Limit::HostAllocation).code(),
        2
    );
}

/// Settles `candidates` on `state` and returns the raw settlement.
fn settle_raw(
    state: &mut WorldlineState,
    candidates: Vec<SchedulerEchoOperationCandidateV1>,
) -> Result<EchoOperationActionBatchSettlementV1, EchoOperationCommitErrorV1> {
    let writer_head = head(state);
    let state_root_before = state.state_root();
    settlement::settle_action_batch_v1(
        candidates,
        writer_head,
        state,
        &mut crate::tick_patch::StateJournal::default(),
        state_root_before,
        GlobalTick::from_raw(1),
        crate::POLICY_ID_NO_POLICY_V0,
        true,
    )
}

/// flyingrobots/echo#1065 acceptance 2, settlement half: a candidate that
/// ends `Failed` (a missing atom, with its observation) reaches the one
/// Action-batch authority, which makes no commit: the state, its root and
/// the frontier are unchanged, and the member's decision is terminal.
#[test]
fn failed_candidate_does_not_advance_the_parent() {
    let installed = installed();
    let mut state = state(None, None);
    let on = basis(&state);
    let read = hello_read(&installed, &state, on);
    let preparation = prepare(&installed, &read, &state, on);
    let EchoOperationPreparationV1::BoundedRead(prepared) = &preparation else {
        panic!("a bounded-read preparation: {preparation:?}");
    };
    assert!(
        matches!(prepared.arm(), EchoOperationBoundedReadArmV1::Failed { .. }),
        "the read fails: {prepared:?}"
    );
    assert!(
        prepared.observation().is_some(),
        "the failure keeps its observation"
    );
    let expected = prepared.clone();
    let root_before = state.state_root();
    let tick_before = state.current_tick();

    let batch = vec![candidate(0, &state, &read, preparation)];
    let settled = settle_raw(&mut state, batch).expect("the unit settles");
    let EchoOperationActionBatchSettlementV1::NoCommit(members) = settled else {
        panic!("a unit with a bounded read and no committing candidate makes no commit");
    };
    assert_eq!(members.len(), 1);
    assert_eq!((members[0].0, members[0].1), ([100; 32], [110; 32]));
    // The member's decision is the terminal `Failed` arm with its observation,
    // exactly as prepared (C016 Table 66 tag 6).
    match &members[0].2 {
        EchoOperationNoCommitDecisionV1::BoundedRead(recorded) => {
            assert_eq!(recorded.arm(), expected.arm());
            assert!(matches!(
                recorded.arm(),
                EchoOperationBoundedReadArmV1::Failed { .. }
            ));
            assert_eq!(recorded.observation(), expected.observation());
        }
        other => panic!("the member keeps its Failed arm: {other:?}"),
    }
    assert_eq!(state.state_root(), root_before, "the state is unchanged");
    assert_eq!(
        state.current_tick(),
        tick_before,
        "the frontier is unchanged"
    );
}

/// flyingrobots/echo#1065 acceptance 7: the empty-candidate-vector boundary
/// of the batch function. An empty unit has nothing to settle and changes no
/// state. Pinned exactly: with the bounded-read flag it is an empty no-commit
/// settlement (N6-b); without it the batch authority refuses it as
/// `AttributionIncomplete`, so an empty fixed unit can never commit either.
#[test]
fn empty_candidate_vector_makes_no_commit() {
    let mut state = state(atom(document(), b"hello"), None);
    let root_before = state.state_root();
    let tick_before = state.current_tick();
    assert!(matches!(
        settle_raw(&mut state, Vec::new()),
        Ok(EchoOperationActionBatchSettlementV1::NoCommit(members)) if members.is_empty()
    ));
    let state_root_before = state.state_root();
    let fixed = settlement::settle_action_batch_v1(
        Vec::new(),
        head(&state),
        &mut state,
        &mut crate::tick_patch::StateJournal::default(),
        state_root_before,
        GlobalTick::from_raw(1),
        crate::POLICY_ID_NO_POLICY_V0,
        false,
    );
    assert!(matches!(
        fixed,
        Err(EchoOperationCommitErrorV1::AttributionIncomplete {
            decided: 0,
            entries: 0
        })
    ));
    assert_eq!(state.state_root(), root_before);
    assert_eq!(state.current_tick(), tick_before);
}

/// The reader-predicate gate for V4 at `validate_bounded_read_arm`, the
/// narrowest boundary where it fails alone (flyingrobots/echo#1372; C016 N4
/// rule 6): at the host, the unit replay of flyingrobots/echo#1289 also
/// refuses a stale refusal whose basis holds. The vector is refused for V4,
/// and accepted with only that check removed.
#[test]
pub(crate) fn stale_refusal_predicate_is_proved_by_a_mutation() {
    use crate::echo_operation::reader_predicate::{
        disable_reader_predicate_for_test, ReaderPredicateV1 as Pred,
    };
    let installed = installed();
    let state = state(atom(document(), b"hello"), None);
    let claimed = basis(&state);
    let read = hello_read(&installed, &state, claimed);
    let recorded = EchoOperationBoundedReadArmV1::RefusedStale {
        invocation_id: read.invocation_id,
        evaluation_basis_id: claimed.identity(),
    };
    let grants = BTreeMap::new();
    let check = || {
        action_record::validate_bounded_read_arm(
            &recorded,
            &installed,
            &read.canonical_invocation_bytes,
            claimed,
            &state,
            crate::POLICY_ID_NO_POLICY_V0,
            RecordedBoundedReadGrantsV1 {
                grants: &grants,
                attempt_position: 0,
                worldline: claimed.writer_head().worldline_id,
            },
        )
    };
    let error = check().expect_err("the basis holds");
    assert!(error.0.starts_with(Pred::V4.label()), "{error:?}");
    let _off = disable_reader_predicate_for_test(Pred::V4);
    assert_eq!(check(), Ok(None), "V4 is the only check that refuses it");
}
