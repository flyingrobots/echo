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
    create_invocation, node, package_budget, prepare, state_with,
};
use super::super::EchoOperationPreparationV1;
use super::dispatch_count;

/// Both fixed kinds are prepared by exactly one `AdmittedEvaluator::evaluate`
/// call each (flyingrobots/echo#1043, first test).
#[test]
fn fixed_ops_dispatch_through_admitted_evaluator() {
    let cas = compare_and_set_installation();
    let create = create_installation();
    let present = node("present");
    let absent = node("absent");
    let state = state_with(&[present]);
    let budget = package_budget();

    dispatch_count::reset();
    let commit = compare_and_set_invocation(&cas, &state, present, b"before", b"after", budget);
    assert!(matches!(
        prepare(&cas, &commit, &state, &state),
        EchoOperationPreparationV1::Prepared(_)
    ));
    assert_eq!(
        dispatch_count::read(),
        [1, 0],
        "compare-and-set evaluations"
    );

    let created = create_invocation(&create, &state, absent, b"created", budget);
    assert!(matches!(
        prepare(&create, &created, &state, &state),
        EchoOperationPreparationV1::Prepared(_)
    ));
    assert_eq!(
        dispatch_count::read(),
        [1, 1],
        "create-if-absent evaluations"
    );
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
        EvaluationVerdict::Obstructed(HostObstruction { cause }) => Verdict::Host(cause),
        EvaluationVerdict::Violated(InvariantDiagnostic { cause }) => Verdict::Invariant(cause),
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
        Err(fault) => match fault {},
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
/// `Violated`. P2 and P6 are "None" in Table 39; they are classed V here
/// because package decoding bounds both (reported in the pull request).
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
