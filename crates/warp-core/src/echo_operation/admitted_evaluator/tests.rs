// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Witnesses that fixed operations run behind the common evaluator, and that
//! each cause reaches the verdict class ruling C007 assigns it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly"
)]

use super::super::fixed_characterization_tests::{
    compare_and_set_installation, compare_and_set_invocation, create_installation,
    create_invocation, node, package_budget, state_with,
};
use super::super::{prepare_operation_through_v1, EchoOperationPreparationV1};

/// Wraps the evaluator in a counter and hands it to the production
/// evaluation step, so the count is of the evaluator calls `ProductionCall`
/// makes.
struct CountingProductionCall {
    calls: std::cell::Cell<u32>,
}

struct CountingEvaluator<'a> {
    inner: &'a dyn super::AdmittedEvaluator,
    calls: &'a std::cell::Cell<u32>,
}

impl super::AdmittedEvaluator for CountingEvaluator<'_> {
    fn evaluate(
        &self,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &super::FrozenParent<'_>,
    ) -> Result<super::EvaluationVerdict, super::InfrastructureFault> {
        self.calls.set(self.calls.get() + 1);
        self.inner.evaluate(admitted, parent)
    }
}

impl super::EvaluationCall for CountingProductionCall {
    fn call(
        &mut self,
        evaluator: &dyn super::AdmittedEvaluator,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &super::FrozenParent<'_>,
    ) -> Result<super::EvaluationVerdict, super::InfrastructureFault> {
        super::ProductionCall.call(
            &CountingEvaluator {
                inner: evaluator,
                calls: &self.calls,
            },
            admitted,
            parent,
        )
    }
}

/// Prepares `invocation` through the production preparation path and the
/// production evaluation step, counting the evaluator calls it makes.
fn prepare_counting(
    installed: &InstalledEchoOperation,
    invocation: &EchoOperationInvocation,
    state: &WorldlineState,
) -> (EchoOperationPreparationV1, u32) {
    let authority = EchoOperationEvaluationAuthorityV1::new();
    let admitted = admit_invocation_v1(
        Some(installed),
        super::super::fixed_characterization_tests::policy(installed),
        &invocation.to_canonical_bytes().expect("invocation encodes"),
        invocation.evaluation_basis,
        state,
        authority.clone(),
        None,
    )
    .expect("fixture invocation admits");
    let mut counting = CountingProductionCall {
        calls: std::cell::Cell::new(0),
    };
    let preparation = prepare_operation_through_v1(
        Some(installed),
        admitted,
        invocation.evaluation_basis,
        state,
        crate::POLICY_ID_NO_POLICY_V0,
        &authority,
        false,
        &mut counting,
    );
    let calls = counting.calls.get();
    (preparation, calls)
}

/// Both fixed kinds are prepared by exactly one `AdmittedEvaluator::evaluate`
/// call each (flyingrobots/echo#1043, first test). The call is observed
/// by wrapping the evaluator the production step `ProductionCall` is handed,
/// not through any global.
#[test]
fn fixed_ops_dispatch_through_admitted_evaluator() {
    let cas = compare_and_set_installation();
    let create = create_installation();
    let present = node("present");
    let absent = node("absent");
    let state = state_with(&[present]);
    let budget = package_budget();

    let commit = compare_and_set_invocation(&cas, &state, present, b"before", b"after", budget);
    let (preparation, calls) = prepare_counting(&cas, &commit, &state);
    assert!(matches!(
        preparation,
        EchoOperationPreparationV1::Prepared(_)
    ));
    assert_eq!(calls, 1, "compare-and-set evaluations");

    let created = create_invocation(&create, &state, absent, b"created", budget);
    let (preparation, calls) = prepare_counting(&create, &created, &state);
    assert!(matches!(
        preparation,
        EchoOperationPreparationV1::Prepared(_)
    ));
    assert_eq!(calls, 1, "create-if-absent evaluations");
}

use super::super::fixed_characterization_tests::{
    render_batch, ATOM_TYPE, NODE_TYPE, PINNED_BATCH,
};
use super::super::{
    admit_invocation_v1, AdmittedEchoOperationInvocation, EchoOperationEvaluationAuthorityV1,
    EchoOperationInvocation, InstalledEchoOperation,
};
use super::super::{AtomPayload, AttachmentValue, Bytes, NodeKey, NodeRecord, WorldlineState};
use super::{
    AdmittedEvaluator, CompareAndSetEvaluator, CompletedEvaluation, CreateIfAbsentEvaluator,
    EvaluationVerdict, FixedOperationCause, FrozenParent, HostObstruction, InvariantDiagnostic,
    LegacyEvaluation, OutcomeClass, ProgramResult, ProjectionCause,
};

/// The verdict a variant names, without its payload.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Prepared,
    Language(FixedOperationCause),
    Host(FixedOperationCause),
    Invariant(FixedOperationCause),
}

fn shape(verdict: EvaluationVerdict) -> Verdict {
    match verdict {
        EvaluationVerdict::Complete(CompletedEvaluation {
            result: ProgramResult::Legacy(LegacyEvaluation::Prepared(_)),
        }) => Verdict::Prepared,
        EvaluationVerdict::Complete(CompletedEvaluation {
            result: ProgramResult::Legacy(LegacyEvaluation::Refused(cause)),
        }) => Verdict::Language(cause),
        EvaluationVerdict::Obstructed(HostObstruction::Fixed(cause)) => Verdict::Host(cause),
        EvaluationVerdict::Violated(InvariantDiagnostic::Fixed(cause)) => Verdict::Invariant(cause),
        other => panic!("a fixed evaluator gives a fixed verdict, got {other:?}"),
    }
}

fn admit(
    installed: &InstalledEchoOperation,
    invocation: &EchoOperationInvocation,
    state: &WorldlineState,
) -> AdmittedEchoOperationInvocation {
    admit_invocation_v1(
        Some(installed),
        super::super::fixed_characterization_tests::policy(installed),
        &invocation.to_canonical_bytes().expect("invocation encodes"),
        invocation.evaluation_basis,
        state,
        EchoOperationEvaluationAuthorityV1::new(),
        None,
    )
    .expect("fixture invocation admits")
}

fn evaluator_for<'a>(installed: &'a InstalledEchoOperation) -> Box<dyn AdmittedEvaluator + 'a> {
    match installed.program {
        super::super::EchoOperationProgram::AnchoredNodeAttachmentCompareAndSet {
            required_node_type,
            required_attachment_type,
            max_replacement_bytes,
        } => Box::new(CompareAndSetEvaluator::new(
            installed,
            required_node_type,
            required_attachment_type,
            max_replacement_bytes,
        )),
        super::super::EchoOperationProgram::AnchoredNodeAttachmentCreateIfAbsent {
            required_node_type,
            required_attachment_type,
            max_replacement_bytes,
        } => Box::new(CreateIfAbsentEvaluator::new(
            installed,
            required_node_type,
            required_attachment_type,
            max_replacement_bytes,
        )),
        _ => panic!("fixture installs a fixed kind"),
    }
}

/// Evaluates `admitted` with `installed`'s evaluator against `state`.
fn verdict(
    installed: &InstalledEchoOperation,
    admitted: &AdmittedEchoOperationInvocation,
    state: &WorldlineState,
) -> Verdict {
    let parent = FrozenParent {
        state,
        basis: admitted.invocation.evaluation_basis,
        policy_id: crate::POLICY_ID_NO_POLICY_V0,
    };
    match evaluator_for(installed).evaluate(admitted, &parent) {
        Ok(verdict) => shape(verdict),
        Err(fault) => panic!("no fixed cause is class I, got {fault:?}"),
    }
}

/// The fixture state with the anchored node replaced by `record` and
/// `attachment`.
fn state_holding(
    target: NodeKey,
    record: NodeRecord,
    attachment: Option<AttachmentValue>,
) -> WorldlineState {
    let mut state = state_with(&[]);
    let store = state
        .warp_state_mut()
        .store_mut(&target.warp_id)
        .expect("fixture warp exists");
    store.insert_node(target.local_id, record);
    store.set_node_attachment(target.local_id, attachment);
    state
}

fn node_record(label: &str) -> NodeRecord {
    NodeRecord {
        ty: crate::make_type_id(label),
    }
}

fn atom(type_label: &str) -> AttachmentValue {
    AttachmentValue::Atom(AtomPayload::new(
        crate::make_type_id(type_label),
        Bytes::from_static(b"before"),
    ))
}

/// Oracle: C007 Table 38 (each code's class) and Table 39 (each overloaded
/// code's causes): L to `Complete(Legacy)`, H to `Obstructed`, V to
/// `Violated`. This checks the mapping table only; the tests below drive
/// real fixtures through the evaluator for every reachable cause. P2 and P6
/// are "None" in Table 39 (they decide no Action on the surveyed path); V is
/// this implementation's defensive fallback for them, not a C007 class.
#[test]
fn every_fixed_cause_takes_its_matrix_class() {
    use FixedOperationCause as C;
    use OutcomeClass::{Host as H, Invariant as V, Language as L};
    use ProjectionCause as P;
    let table = [
        (C::ProgramInvocationKindMismatch, V), // O2
        (C::MissingAnchor, V),                 // O4
        (C::ReplacementTooLarge, L),
        (C::ObservationChanged, H),
        (C::ObservationUnavailable, H),
        (C::BudgetExhausted, H),       // B1
        (C::InvocationWarpMissing, L), // F1
        (C::ObservedWarpMissing, H),   // F2
        (C::AncestorWarpMissing, V),   // F3
        (C::MalformedDescent, V),      // F4
        (C::FootprintMismatch, V),     // F5
        (C::NodeMissing, L),
        (C::NodeTypeMismatch, L),
        (C::AttachmentMissing, L),
        (C::AttachmentNotAtom, L),
        (C::AttachmentTypeMismatch, L),
        (C::PreconditionMismatch, L),
        (C::Projection(P::InputNotCanonical), V),     // P1
        (C::Projection(P::BoundUnrepresentable), V),  // P2, "None"
        (C::Projection(P::OutputRefused), L),         // P3
        (C::Projection(P::ExpressionFailed), V),      // P4
        (C::Projection(P::ResultNotCanonical), V),    // P5
        (C::Projection(P::LengthUnrepresentable), V), // P6, "None"
        (C::Projection(P::ResultExceedsBound), V),    // P7
        (C::Projection(P::ResultInvalid), V),         // P8
    ];
    for (cause, class) in table {
        assert_eq!(cause.class(), class, "{cause:?}");
        let expected = match class {
            L => Verdict::Language(cause),
            H => Verdict::Host(cause),
            V => Verdict::Invariant(cause),
        };
        assert_eq!(shape(cause.verdict()), expected, "{cause:?}");
    }
}

#[test]
fn compare_and_set_success_is_complete_legacy() {
    let cas = compare_and_set_installation();
    let present = node("present");
    let state = state_with(&[present]);
    let invocation =
        compare_and_set_invocation(&cas, &state, present, b"before", b"after", package_budget());
    assert_eq!(
        verdict(&cas, &admit(&cas, &invocation, &state), &state),
        Verdict::Prepared
    );
}

#[test]
fn create_if_absent_success_is_complete_legacy() {
    let create = create_installation();
    let absent = node("absent");
    let state = state_with(&[]);
    let invocation = create_invocation(&create, &state, absent, b"created", package_budget());
    assert_eq!(
        verdict(&create, &admit(&create, &invocation, &state), &state),
        Verdict::Prepared
    );
}

/// A compare-and-set `PreconditionMismatch` is the operation's tagged
/// language-class result (C007 M3), and settles with the receipt bytes
/// captured before the evaluator existed.
#[test]
fn fixed_precondition_mismatch_is_language_class() {
    let cas = compare_and_set_installation();
    let present = node("present");
    let state = state_with(&[present]);
    let invocation =
        compare_and_set_invocation(&cas, &state, present, b"other", b"after", package_budget());
    assert_eq!(
        verdict(&cas, &admit(&cas, &invocation, &state), &state),
        Verdict::Language(FixedOperationCause::PreconditionMismatch)
    );
    assert_eq!(render_batch(), PINNED_BATCH);
}

#[test]
fn create_if_absent_precondition_mismatch_is_language_class() {
    let create = create_installation();
    let absent = node("absent");
    let empty = state_with(&[]);
    let invocation = create_invocation(&create, &empty, absent, b"created", package_budget());
    let admitted = admit(&create, &invocation, &empty);
    assert_eq!(
        verdict(&create, &admitted, &state_with(&[absent])),
        Verdict::Language(FixedOperationCause::PreconditionMismatch)
    );
}

#[test]
fn replacement_too_large_is_language_class() {
    let cas = compare_and_set_installation();
    let present = node("present");
    let state = state_with(&[present]);
    let invocation =
        compare_and_set_invocation(&cas, &state, present, b"before", &[7; 17], package_budget());
    assert_eq!(
        verdict(&cas, &admit(&cas, &invocation, &state), &state),
        Verdict::Language(FixedOperationCause::ReplacementTooLarge)
    );
}

/// The compare-and-set graph preconditions, each reached by evaluating an
/// admitted invocation against a state where only that precondition fails.
#[test]
fn compare_and_set_graph_preconditions_are_language_class() {
    let cas = compare_and_set_installation();
    let present = node("present");
    let admission_state = state_with(&[present]);
    let invocation = compare_and_set_invocation(
        &cas,
        &admission_state,
        present,
        b"before",
        b"after",
        package_budget(),
    );
    let admitted = admit(&cas, &invocation, &admission_state);
    let cases = [
        (state_with(&[]), FixedOperationCause::NodeMissing),
        (
            state_holding(present, node_record("other-node"), Some(atom(ATOM_TYPE))),
            FixedOperationCause::NodeTypeMismatch,
        ),
        (
            state_holding(present, node_record(NODE_TYPE), None),
            FixedOperationCause::AttachmentMissing,
        ),
        (
            state_holding(
                present,
                node_record(NODE_TYPE),
                Some(AttachmentValue::Descend(crate::make_warp_id("elsewhere"))),
            ),
            FixedOperationCause::AttachmentNotAtom,
        ),
        (
            state_holding(present, node_record(NODE_TYPE), Some(atom("other-atom"))),
            FixedOperationCause::AttachmentTypeMismatch,
        ),
    ];
    for (state, cause) in cases {
        assert_eq!(
            verdict(&cas, &admitted, &state),
            Verdict::Language(cause),
            "{cause:?}"
        );
    }
}

#[test]
fn exhausted_delegated_budget_is_host_class() {
    let cas = compare_and_set_installation();
    let present = node("present");
    let state = state_with(&[present]);
    let invocation = compare_and_set_invocation(
        &cas,
        &state,
        present,
        b"before",
        b"after",
        crate::EchoOperationBudgetV1::new(4, 4_096, 36),
    );
    assert_eq!(
        verdict(&cas, &admit(&cas, &invocation, &state), &state),
        Verdict::Host(FixedOperationCause::BudgetExhausted)
    );
}

/// O2: an evaluator handed the other fixed kind's invocation reports an
/// invariant failure; admission excludes it on the Action path.
#[test]
fn program_and_invocation_kind_disagreement_is_invariant_class() {
    let cas = compare_and_set_installation();
    let create = create_installation();
    let absent = node("absent");
    let state = state_with(&[]);
    let invocation = create_invocation(&create, &state, absent, b"created", package_budget());
    let admitted = admit(&create, &invocation, &state);
    assert_eq!(
        verdict(&cas, &admitted, &state),
        Verdict::Invariant(FixedOperationCause::ProgramInvocationKindMismatch)
    );
}

/// F1: the warp the invocation names has no instance in the evaluated state.
#[test]
fn invocation_warp_without_instance_is_language_class() {
    let create = create_installation();
    let absent = node("absent");
    let state = state_with(&[]);
    let invocation = create_invocation(&create, &state, absent, b"created", package_budget());
    let admitted = admit(&create, &invocation, &state);
    let mut elsewhere = crate::WarpState::new();
    let root = NodeKey {
        warp_id: crate::make_warp_id("other-warp"),
        local_id: crate::make_node_id("other-root"),
    };
    let mut store = crate::GraphStore::new(root.warp_id);
    store.insert_node(root.local_id, node_record("other-root-type"));
    elsewhere.upsert_instance(
        crate::WarpInstance {
            warp_id: root.warp_id,
            root_node: root.local_id,
            parent: None,
        },
        store,
    );
    let other = WorldlineState::new(elsewhere, root).expect("other state is lawful");
    assert_eq!(
        verdict(&create, &admitted, &other),
        Verdict::Language(FixedOperationCause::InvocationWarpMissing)
    );
}

/// P3: a projected result larger than its declared output bound is the
/// operation's tagged language-class result.
#[test]
fn projected_result_over_its_bound_is_language_class() {
    let (installed, state, basis, policy, invocation, _) =
        super::super::tests::projected_create_fixture(1);
    let admitted = admit_invocation_v1(
        Some(&installed),
        policy,
        &invocation.to_canonical_bytes().expect("invocation encodes"),
        basis,
        &state,
        EchoOperationEvaluationAuthorityV1::new(),
        None,
    )
    .expect("bounded invocation admits before evaluation");
    assert_eq!(
        verdict(&installed, &admitted, &state),
        Verdict::Language(FixedOperationCause::Projection(
            ProjectionCause::OutputRefused
        ))
    );
}

/// A compare-and-set on `present` whose invocation carries an observation
/// of `observed`, admitted against `state`.
fn observing_admission(
    state: &WorldlineState,
    present: NodeKey,
    observed: NodeKey,
) -> (InstalledEchoOperation, AdmittedEchoOperationInvocation) {
    let cas = compare_and_set_installation();
    let invocation =
        compare_and_set_invocation(&cas, state, present, b"before", b"after", package_budget());
    let observation = super::super::EchoOperationObservationV1::capture(
        state,
        invocation.evaluation_basis,
        &[observed],
    )
    .expect("the observation is captured");
    let invocation = invocation.with_observation(observation);
    let admitted = admit(&cas, &invocation, state);
    (cas, admitted)
}

#[test]
fn changed_observation_is_host_class() {
    let present = node("present");
    let watched = node("watched");
    let state = state_with(&[present, watched]);
    let (cas, admitted) = observing_admission(&state, present, watched);
    let mut changed = state_with(&[present, watched]);
    changed
        .warp_state_mut()
        .store_mut(&watched.warp_id)
        .expect("fixture warp exists")
        .set_node_attachment(watched.local_id, Some(atom("changed-atom")));
    assert_eq!(
        verdict(&cas, &admitted, &changed),
        Verdict::Host(FixedOperationCause::ObservationChanged)
    );
}

/// An observed slot that no longer holds an atom or nothing cannot be read.
#[test]
fn unreadable_observed_slot_is_host_class() {
    let present = node("present");
    let watched = node("watched");
    let state = state_with(&[present, watched]);
    let (cas, admitted) = observing_admission(&state, present, watched);
    let mut unreadable = state_with(&[present, watched]);
    unreadable
        .warp_state_mut()
        .store_mut(&watched.warp_id)
        .expect("fixture warp exists")
        .set_node_attachment(
            watched.local_id,
            Some(AttachmentValue::Descend(crate::make_warp_id("elsewhere"))),
        );
    assert_eq!(
        verdict(&cas, &admitted, &unreadable),
        Verdict::Host(FixedOperationCause::ObservationUnavailable)
    );
}

/// The fixture state plus a child warp descended from the root node, holding
/// `inner`. With `portal_holds` false the root node's alpha no longer
/// descends to the child.
fn state_with_child(present: NodeKey, inner: NodeKey, portal_holds: bool) -> WorldlineState {
    let mut state = state_with(&[present]);
    let root = *state.root();
    let mut child = crate::GraphStore::new(inner.warp_id);
    child.insert_node(inner.local_id, node_record(NODE_TYPE));
    child.set_node_attachment(inner.local_id, Some(atom(ATOM_TYPE)));
    let warp_state = state.warp_state_mut();
    warp_state.upsert_instance(
        crate::WarpInstance {
            warp_id: inner.warp_id,
            root_node: inner.local_id,
            parent: Some(crate::AttachmentKey::node_alpha(root)),
        },
        child,
    );
    let portal = if portal_holds {
        AttachmentValue::Descend(inner.warp_id)
    } else {
        atom(ATOM_TYPE)
    };
    warp_state
        .store_mut(&root.warp_id)
        .expect("root warp exists")
        .set_node_attachment(root.local_id, Some(portal));
    state
}

fn child_node() -> NodeKey {
    NodeKey {
        warp_id: crate::make_warp_id("characterization-child-warp"),
        local_id: crate::make_node_id("inner"),
    }
}

/// F2: the warp of an observed node has no instance in the evaluated state.
#[test]
fn observed_warp_without_instance_is_host_class() {
    let present = node("present");
    let inner = child_node();
    let state = state_with_child(present, inner, true);
    let (cas, admitted) = observing_admission(&state, present, inner);
    assert_eq!(
        verdict(&cas, &admitted, &state_with(&[present])),
        Verdict::Host(FixedOperationCause::ObservedWarpMissing)
    );
}

/// F4: the stored portal above the invocation's warp no longer descends to
/// it.
#[test]
fn portal_that_does_not_descend_is_invariant_class() {
    let present = node("present");
    let inner = child_node();
    let state = state_with_child(present, inner, true);
    let cas = compare_and_set_installation();
    let invocation =
        compare_and_set_invocation(&cas, &state, inner, b"before", b"after", package_budget());
    let admitted = admit(&cas, &invocation, &state);
    assert_eq!(
        verdict(&cas, &admitted, &state_with_child(present, inner, false)),
        Verdict::Invariant(FixedOperationCause::MalformedDescent)
    );
}

const ECHO_OPERATION: &str = include_str!("../../echo_operation.rs");

/// The production entry point `prepare_operation_v1` is exactly one call of
/// `prepare_operation_through_v1` with `ProductionCall`, the body the
/// dispatch witness runs. Its whole declaration and body are compared as a
/// whitespace-normalized token sequence, so any change to the wrapper (a
/// second preparation, a different evaluation step) fails here until this
/// pin is deliberately updated.
#[test]
fn production_entry_point_is_the_witnessed_instantiation() {
    let start = ECHO_OPERATION
        .find("pub(crate) fn prepare_operation_v1(")
        .expect("the entry point exists");
    let end = ECHO_OPERATION[start..]
        .find("\n}\n")
        .expect("the entry point ends");
    let normalized: Vec<&str> = ECHO_OPERATION[start..start + end + 2]
        .split_whitespace()
        .collect();
    let expected: Vec<&str> = "pub(crate) fn prepare_operation_v1(
        installed: Option<&InstalledEchoOperation>,
        admitted: AdmittedEchoOperationInvocation,
        current_basis: EchoOperationEvaluationBasisV1,
        state: &WorldlineState,
        policy_id: u32,
        evaluation_authority: &EchoOperationEvaluationAuthorityV1,
        origin_corroborated: bool,
    ) -> EchoOperationPreparationV1 {
        prepare_operation_through_v1(
            installed,
            admitted,
            current_basis,
            state,
            policy_id,
            evaluation_authority,
            origin_corroborated,
            &mut admitted_evaluator::ProductionCall,
        )
    }"
    .split_whitespace()
    .collect();
    assert_eq!(normalized, expected);
}

/// An evaluation step that stops with one fixed cause, as the evaluator
/// would report it (C007 Tables 38 and 39).
struct CauseCall(super::FixedOperationCause);

impl super::EvaluationCall for CauseCall {
    fn call(
        &mut self,
        _: &dyn super::AdmittedEvaluator,
        _: &AdmittedEchoOperationInvocation,
        _: &super::FrozenParent<'_>,
    ) -> Result<super::EvaluationVerdict, super::InfrastructureFault> {
        Ok(self.0.verdict())
    }
}

/// C016 Required outcomes (flyingrobots/echo#1372): `prepare_action_typed_v1`
/// returns the same typed cause to the writer, on its admitted invocation,
/// and to recovery, which re-admits the member from the retained invocation
/// bytes and the admission evidence its record keeps. For every fixed cause,
/// and for a prepared compare-and-set; the writer's public result is the
/// projection of that typed cause (rule 5a: its kind and cause byte).
///
/// The cause is injected here on both sides, so this proves the projection
/// and the shared path, not the evaluator. Eight causes are also driven
/// through the production evaluator in
/// `prepare_action_typed_v1_gives_writer_and_recovery_the_natural_fixed_cause`.
/// The rest are injected only, because no fixture here reaches them
/// through the production evaluator: the kind mismatch, the anchor and warp
/// causes, the descent and footprint causes, an observation that changed or
/// is unavailable, and every `Projection` sub-cause.
#[test]
fn prepare_action_typed_v1_gives_writer_and_recovery_the_same_fixed_cause() {
    use super::super::{
        action_record::ObstructionCauseV1, prepare_action_typed_v1, project_typed_preparation_v1,
        readmit_recorded_action_v1, RecordedBoundedReadGrantsV1, TypedCauseV1,
    };
    use super::{FixedOperationCause as C, ProjectionCause as P};
    let installed = compare_and_set_installation();
    let present = node("present");
    let state = state_with(&[present]);
    let invocation = compare_and_set_invocation(
        &installed,
        &state,
        present,
        b"before",
        b"after",
        package_budget(),
    );
    let bytes = invocation.to_canonical_bytes().expect("invocation encodes");
    let authority = EchoOperationEvaluationAuthorityV1::new();
    let writer = admit_invocation_v1(
        Some(&installed),
        super::super::fixed_characterization_tests::policy(&installed),
        &bytes,
        invocation.evaluation_basis,
        &state,
        authority,
        None,
    )
    .expect("fixture invocation admits");
    let grants = std::collections::BTreeMap::new();
    let recovery = readmit_recorded_action_v1(
        &installed,
        &bytes,
        writer.admission_policy.maximum_delegated_budget,
        writer.admission_policy_id,
        writer.admission_id,
        RecordedBoundedReadGrantsV1 {
            grants: &grants,
            attempt_position: 0,
            worldline: invocation.evaluation_basis.writer_head().worldline_id,
        },
    )
    .expect("recovery re-admits the member from its evidence");
    let typed = |admitted: &AdmittedEchoOperationInvocation,
                 step: &mut dyn super::EvaluationCall| {
        prepare_action_typed_v1(
            Some(&installed),
            admitted,
            invocation.evaluation_basis,
            &state,
            crate::POLICY_ID_NO_POLICY_V0,
            &admitted.evaluation_authority,
            false,
            step,
        )
    };

    // A prepared compare-and-set.
    let written = typed(&writer, &mut super::ProductionCall);
    assert!(matches!(written.cause(), TypedCauseV1::FixedPrepared(_)));
    assert_eq!(
        written.cause(),
        typed(&recovery, &mut super::ProductionCall).cause()
    );

    for cause in [
        C::ProgramInvocationKindMismatch,
        C::MissingAnchor,
        C::ReplacementTooLarge,
        C::ObservationChanged,
        C::ObservationUnavailable,
        C::BudgetExhausted,
        C::InvocationWarpMissing,
        C::ObservedWarpMissing,
        C::AncestorWarpMissing,
        C::MalformedDescent,
        C::FootprintMismatch,
        C::NodeMissing,
        C::NodeTypeMismatch,
        C::AttachmentMissing,
        C::AttachmentNotAtom,
        C::AttachmentTypeMismatch,
        C::PreconditionMismatch,
        C::Projection(P::InputNotCanonical),
        C::Projection(P::BoundUnrepresentable),
        C::Projection(P::OutputRefused),
        C::Projection(P::ExpressionFailed),
        C::Projection(P::ResultNotCanonical),
        C::Projection(P::LengthUnrepresentable),
        C::Projection(P::ResultExceedsBound),
        C::Projection(P::ResultInvalid),
    ] {
        let written = typed(&writer, &mut CauseCall(cause));
        let recovered = typed(&recovery, &mut CauseCall(cause));
        assert_eq!(
            written.cause(),
            TypedCauseV1::FixedCause(cause),
            "{cause:?}"
        );
        assert_eq!(written.cause(), recovered.cause(), "{cause:?}");
        // The public result is the typed cause's projection.
        let recorded = match project_typed_preparation_v1(Some(&installed), writer.clone(), written)
        {
            EchoOperationPreparationV1::Obstructed(obstruction) => obstruction,
            EchoOperationPreparationV1::Violated(violator) => violator.obstruction,
            other => panic!("{cause:?} projects to a refusal, got {other:?}"),
        };
        assert_eq!(
            (recorded.kind, recorded.cause),
            (cause.kind(), ObstructionCauseV1::of(cause)),
            "{cause:?}"
        );
    }
}

/// A one-warp state like `state_with(&[target])`, with `target` shaped by
/// `shape` instead of holding the fixture's atom.
fn state_shaped(
    target: NodeKey,
    shape: impl FnOnce(&mut crate::GraphStore, crate::NodeId),
) -> crate::WorldlineState {
    use super::super::fixed_characterization_tests::warp;
    let root_node = crate::make_node_id("characterization-root");
    let mut store = crate::GraphStore::new(warp());
    store.insert_node(
        root_node,
        crate::NodeRecord {
            ty: crate::make_type_id("characterization-root-type"),
        },
    );
    shape(&mut store, target.local_id);
    let mut warp_state = crate::WarpState::new();
    warp_state.upsert_instance(
        crate::WarpInstance {
            warp_id: warp(),
            root_node,
            parent: None,
        },
        store,
    );
    crate::WorldlineState::new(
        warp_state,
        NodeKey {
            warp_id: warp(),
            local_id: root_node,
        },
    )
    .expect("fixture state is lawful")
}

/// C016 Required outcomes (flyingrobots/echo#1372), driven through the
/// production evaluator: for each fixed cause a compare-and-set or a create
/// reaches naturally, the writer (on its admitted invocation) and recovery
/// (which re-admits from the retained bytes and admission evidence) both
/// get exactly the cause the deciding parent warrants. The invocation is
/// admitted at the fixture state and decided at a parent that differs from
/// it, so an evaluator or a parent other than the deciding one gives
/// another cause. The causes no fixture reaches through the production
/// evaluator are injected in
/// `prepare_action_typed_v1_gives_writer_and_recovery_the_same_fixed_cause`.
#[test]
fn prepare_action_typed_v1_gives_writer_and_recovery_the_natural_fixed_cause() {
    use super::super::fixed_characterization_tests::{policy, ATOM_TYPE, NODE_TYPE};
    use super::super::{
        prepare_action_typed_v1, readmit_recorded_action_v1, RecordedBoundedReadGrantsV1,
        TypedCauseV1,
    };
    use super::FixedOperationCause as C;
    use crate::attachment::{AtomPayload, AttachmentValue};
    use crate::EchoOperationBudgetV1;
    let atom = |ty: &str, bytes: &'static [u8]| {
        Some(AttachmentValue::Atom(AtomPayload::new(
            crate::make_type_id(ty),
            bytes::Bytes::from_static(bytes),
        )))
    };
    let node_of = |store: &mut crate::GraphStore, id: crate::NodeId, ty: &str| {
        store.insert_node(
            id,
            crate::NodeRecord {
                ty: crate::make_type_id(ty),
            },
        );
    };
    let cas = compare_and_set_installation();
    let create = create_installation();
    let present = node("present");
    let absent = node("absent");
    let state = state_with(&[present]);
    let empty = state_with(&[]);
    let budget = package_budget();
    let cas_with = |expected: &[u8], replacement: &[u8], budget| {
        compare_and_set_invocation(&cas, &state, present, expected, replacement, budget)
    };
    let created = |budget| create_invocation(&create, &empty, absent, b"created", budget);
    let committing = cas_with(b"before", b"after", budget);
    // (label, installation, invocation, admission state, deciding parent,
    // expected cause)
    let cases = [
        (
            "cas precondition mismatch",
            &cas,
            cas_with(b"other", b"after", budget),
            &state,
            state.clone(),
            C::PreconditionMismatch,
        ),
        (
            "cas replacement too large",
            &cas,
            cas_with(b"before", &[7; 17], budget),
            &state,
            state.clone(),
            C::ReplacementTooLarge,
        ),
        (
            "cas budget exhausted",
            &cas,
            cas_with(
                b"before",
                b"after",
                EchoOperationBudgetV1::new(4, 4_096, 36),
            ),
            &state,
            state.clone(),
            C::BudgetExhausted,
        ),
        (
            "cas node missing at the parent",
            &cas,
            committing.clone(),
            &state,
            state_with(&[]),
            C::NodeMissing,
        ),
        (
            "cas node of another type at the parent",
            &cas,
            committing.clone(),
            &state,
            state_shaped(present, |store, id| {
                node_of(store, id, "another-node-type");
                store.set_node_attachment(id, atom(ATOM_TYPE, b"before"));
            }),
            C::NodeTypeMismatch,
        ),
        (
            "cas attachment missing at the parent",
            &cas,
            committing.clone(),
            &state,
            state_shaped(present, |store, id| node_of(store, id, NODE_TYPE)),
            C::AttachmentMissing,
        ),
        (
            "cas attachment of another type at the parent",
            &cas,
            committing.clone(),
            &state,
            state_shaped(present, |store, id| {
                node_of(store, id, NODE_TYPE);
                store.set_node_attachment(id, atom("another-atom-type", b"before"));
            }),
            C::AttachmentTypeMismatch,
        ),
        (
            "cas attachment that descends at the parent",
            &cas,
            committing.clone(),
            &state,
            state_shaped(present, |store, id| {
                node_of(store, id, NODE_TYPE);
                store.set_node_attachment(
                    id,
                    Some(AttachmentValue::Descend(crate::make_warp_id("elsewhere"))),
                );
            }),
            C::AttachmentNotAtom,
        ),
        (
            "cas changed atom at the parent",
            &cas,
            committing.clone(),
            &state,
            state_shaped(present, |store, id| {
                node_of(store, id, NODE_TYPE);
                store.set_node_attachment(id, atom(ATOM_TYPE, b"changed"));
            }),
            C::PreconditionMismatch,
        ),
        (
            "create budget exhausted",
            &create,
            created(EchoOperationBudgetV1::new(3, 64, 64)),
            &empty,
            empty.clone(),
            C::BudgetExhausted,
        ),
        (
            "create occupied at the parent",
            &create,
            created(budget),
            &empty,
            state_with(&[absent]),
            C::PreconditionMismatch,
        ),
    ];
    let grants = std::collections::BTreeMap::new();
    for (label, installed, invocation, admission_state, parent, expected) in cases {
        let bytes = invocation.to_canonical_bytes().expect("invocation encodes");
        let writer = admit_invocation_v1(
            Some(installed),
            policy(installed),
            &bytes,
            invocation.evaluation_basis,
            admission_state,
            EchoOperationEvaluationAuthorityV1::new(),
            None,
        )
        .expect("fixture invocation admits");
        let recovery = readmit_recorded_action_v1(
            installed,
            &bytes,
            writer.admission_policy.maximum_delegated_budget,
            writer.admission_policy_id,
            writer.admission_id,
            RecordedBoundedReadGrantsV1 {
                grants: &grants,
                attempt_position: 0,
                worldline: invocation.evaluation_basis.writer_head().worldline_id,
            },
        )
        .expect("recovery re-admits the member from its evidence");
        let typed = |admitted: &AdmittedEchoOperationInvocation| {
            prepare_action_typed_v1(
                Some(installed),
                admitted,
                invocation.evaluation_basis,
                &parent,
                crate::POLICY_ID_NO_POLICY_V0,
                &admitted.evaluation_authority,
                false,
                &mut super::ProductionCall,
            )
            .cause()
        };
        assert_eq!(
            typed(&writer),
            TypedCauseV1::FixedCause(expected),
            "{label}: the writer"
        );
        assert_eq!(
            typed(&recovery),
            TypedCauseV1::FixedCause(expected),
            "{label}: recovery"
        );
    }
}
