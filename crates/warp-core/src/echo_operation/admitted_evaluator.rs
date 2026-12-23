// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns the common evaluator protocol of the one admission path
//! (design B2, Listing 1) and the two fixed operations behind it.
//!
//! Preparation checks the installation, the evaluation authority and the
//! basis, then hands the admitted invocation and its frozen parent to the
//! program kind's [`AdmittedEvaluator`]. The evaluator returns one verdict
//! whose variant is the class ruling C007 assigns to its cause (design,
//! "Validation outcome matrix", Tables 33, 38 and 39). A fixed operation's
//! verdict still settles as the terminal obstruction it settled as before:
//! moving the causes classed V to the O10 abort is C007 owner item 2, not
//! this module's.

use super::*;

/// The frozen parent an admitted invocation is evaluated against: the state,
/// the basis preparation resolved for it, and the patch policy the result is
/// stamped with.
pub(crate) struct FrozenParent<'a> {
    pub(crate) state: &'a WorldlineState,
    pub(crate) basis: EchoOperationEvaluationBasisV1,
    pub(crate) policy_id: u32,
}

/// The one evaluation protocol every admitted program kind runs behind. It is
/// crate-private: an evaluator returns a verdict and never gains commit
/// authority.
pub(crate) trait AdmittedEvaluator {
    /// Evaluates one admitted invocation against its frozen parent.
    fn evaluate(
        &self,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &FrozenParent<'_>,
    ) -> Result<EvaluationVerdict, InfrastructureFault>;
}

/// The evaluation step of preparation: what it does with the program kind's
/// evaluator once the installation, authority and basis checks pass.
pub(crate) trait EvaluationCall {
    fn call(
        &mut self,
        evaluator: &dyn AdmittedEvaluator,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &FrozenParent<'_>,
    ) -> Result<EvaluationVerdict, InfrastructureFault>;
}

/// The production evaluation step: one call of `AdmittedEvaluator::evaluate`.
pub(crate) struct ProductionCall;

impl EvaluationCall for ProductionCall {
    fn call(
        &mut self,
        evaluator: &dyn AdmittedEvaluator,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &FrozenParent<'_>,
    ) -> Result<EvaluationVerdict, InfrastructureFault> {
        evaluator.evaluate(admitted, parent)
    }
}

/// The outcome of one evaluation, by the class of its cause (C007, Table 33).
#[expect(
    clippy::large_enum_variant,
    reason = "a completed verdict is moved once into the boxed prepared record"
)]
#[derive(Debug)]
pub(crate) enum EvaluationVerdict {
    /// Class L: the admitted program, run on the frozen parent, defined this
    /// result.
    Complete(CompletedEvaluation),
    /// Class H: an external precondition or a host rule stopped the candidate.
    Obstructed(HostObstruction),
    /// Class V: a check failed that admission or Echo's own construction
    /// should have made impossible.
    Violated(InvariantDiagnostic),
}

/// A completed evaluation. A fixed operation's accesses and counters are
/// carried inside its legacy result.
#[derive(Debug)]
pub(crate) struct CompletedEvaluation {
    pub(crate) result: ProgramResult,
}

/// A completed evaluation's result, tagged by its semantics.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "moved once into its consumer; boxing here would add an allocation"
)]
pub(crate) enum ProgramResult {
    /// The fixed operations' own tagged semantics (O8).
    Legacy(LegacyEvaluation),
    /// A bounded read's complete result: its outcome, empty proposal and
    /// recorded reads (flyingrobots/echo#1046). The Ambyte observation, its
    /// encoding, digest and semantic charge are built from it elsewhere
    /// (flyingrobots/echo#1053, flyingrobots/echo#1054).
    BoundedRead(super::bounded_read_evaluator::BoundedReadEvaluation),
}

/// A fixed operation's tagged result: a prepared consequence, or one of its
/// own refusals (C007 M3), which has no Ambyte analogue.
#[expect(
    clippy::large_enum_variant,
    reason = "moved once into the boxed prepared record; boxing here would add an allocation"
)]
#[derive(Debug)]
pub(crate) enum LegacyEvaluation {
    Prepared(FixedPreparation),
    Refused(FixedOperationCause),
}

/// A host obstruction and its cause.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HostObstruction {
    /// A fixed operation's class-H cause.
    Fixed(FixedOperationCause),
    /// A bounded read's evaluation-time stop (C007, "Aperture codes").
    BoundedRead(super::bounded_read_evaluator::BoundedReadObstruction),
}

/// An invariant failure and its cause.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InvariantDiagnostic {
    /// A fixed operation's class-V cause.
    Fixed(FixedOperationCause),
    /// A bounded read's violation.
    BoundedRead(super::bounded_read_evaluator::BoundedReadViolation),
}

/// Class I: the attempt did not complete for a cause outside the program,
/// the host rules and Echo's own invariants. No fixed-operation cause is
/// class I (C007, Tables 38 and 39).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InfrastructureFault {
    /// An operational limit reached during evaluation, recurring or not
    /// (C005, Table 27, row 3; C007 M7): a void attempt.
    OperationalLimit(super::bounded_read_evaluator::OperationalLimit),
}

/// The class of a cause (C007, Table 33). No fixed-operation cause is class I.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutcomeClass {
    Language,
    Host,
    Invariant,
}

/// Why a fixed operation's evaluation stopped, kept at the resolution of
/// C007 Table 39 where today's obstruction record cannot show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FixedOperationCause {
    /// O2: the program's kind and the invocation's kind disagree.
    ProgramInvocationKindMismatch,
    /// O4: the invocation names no anchor.
    MissingAnchor,
    /// The replacement exceeds the installed program's bound.
    ReplacementTooLarge,
    /// The supplied observation no longer holds.
    ObservationChanged,
    /// The supplied observation's slot cannot be read.
    ObservationUnavailable,
    /// B1: the delegated vector budget ran out during preparation.
    BudgetExhausted,
    /// F1: the warp the invocation names has no instance.
    InvocationWarpMissing,
    /// F2: an observed node's warp has no instance.
    ObservedWarpMissing,
    /// F3: an ancestor warp named by a stored portal has no instance.
    AncestorWarpMissing,
    /// F4: a descent cycle, a parentless non-root warp, or a portal that does
    /// not descend to its child.
    MalformedDescent,
    /// F5: the actual footprint differs from the one Echo declared.
    FootprintMismatch,
    NodeMissing,
    NodeTypeMismatch,
    AttachmentMissing,
    AttachmentNotAtom,
    AttachmentTypeMismatch,
    PreconditionMismatch,
    /// P1 to P8: the application-result projection refused.
    Projection(ProjectionCause),
}

/// The causes of `ResultProjectionInvalid` (C007 Table 39, P1 to P8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProjectionCause {
    /// P1: the application input is not canonical.
    InputNotCanonical,
    /// P2: the output bound is not representable as `usize`.
    BoundUnrepresentable,
    /// P3: an input path is absent or not a record, or the result would
    /// exceed the declared output bound.
    OutputRefused,
    /// P4: the runtime expression fails.
    ExpressionFailed,
    /// P5: the evaluated result cannot be encoded canonically.
    ResultNotCanonical,
    /// P6: the result length is not representable as `u64`.
    LengthUnrepresentable,
    /// P7: the result exceeds the bound after the preflight accepted it.
    ResultExceedsBound,
    /// P8: the output type or the encoded bytes fail validation, or input and
    /// projection presence disagree.
    ResultInvalid,
}

impl FixedOperationCause {
    /// The obstruction category recorded for this cause, as before.
    pub(crate) const fn kind(self) -> EchoOperationObstructionKindV1 {
        use EchoOperationObstructionKindV1 as Kind;
        match self {
            Self::ProgramInvocationKindMismatch | Self::MissingAnchor => Kind::OperationUnavailable,
            Self::ReplacementTooLarge => Kind::ReplacementTooLarge,
            Self::ObservationChanged => Kind::ObservationChanged,
            Self::ObservationUnavailable => Kind::ObservationUnavailable,
            Self::BudgetExhausted => Kind::BudgetExceeded,
            Self::InvocationWarpMissing
            | Self::ObservedWarpMissing
            | Self::AncestorWarpMissing
            | Self::MalformedDescent
            | Self::FootprintMismatch => Kind::FootprintViolation,
            Self::NodeMissing => Kind::NodeMissing,
            Self::NodeTypeMismatch => Kind::NodeTypeMismatch,
            Self::AttachmentMissing => Kind::AttachmentMissing,
            Self::AttachmentNotAtom => Kind::AttachmentNotAtom,
            Self::AttachmentTypeMismatch => Kind::AttachmentTypeMismatch,
            Self::PreconditionMismatch => Kind::PreconditionMismatch,
            Self::Projection(_) => Kind::ResultProjectionInvalid,
        }
    }

    /// The class C007 assigns this cause (Tables 38 and 39).
    pub(crate) const fn class(self) -> OutcomeClass {
        match self {
            Self::ReplacementTooLarge
            | Self::InvocationWarpMissing
            | Self::NodeMissing
            | Self::NodeTypeMismatch
            | Self::AttachmentMissing
            | Self::AttachmentNotAtom
            | Self::AttachmentTypeMismatch
            | Self::PreconditionMismatch
            | Self::Projection(ProjectionCause::OutputRefused) => OutcomeClass::Language,
            Self::ObservationChanged
            | Self::ObservationUnavailable
            | Self::BudgetExhausted
            | Self::ObservedWarpMissing => OutcomeClass::Host,
            // P2 and P6 have no class in Table 39 ("None"): they decide no
            // Action on the surveyed path, because package decoding bounds the
            // output to 64 KiB and `usize` lengths fit in `u64` on supported
            // targets. `Invariant` is this implementation's defensive fallback
            // for a broken invariant, not a class C007 assigns; it has no
            // observable effect today, since every unsuccessful verdict
            // settles as its old obstruction kind.
            Self::ProgramInvocationKindMismatch
            | Self::MissingAnchor
            | Self::AncestorWarpMissing
            | Self::MalformedDescent
            | Self::FootprintMismatch
            | Self::Projection(
                ProjectionCause::InputNotCanonical
                | ProjectionCause::BoundUnrepresentable
                | ProjectionCause::ExpressionFailed
                | ProjectionCause::ResultNotCanonical
                | ProjectionCause::LengthUnrepresentable
                | ProjectionCause::ResultExceedsBound
                | ProjectionCause::ResultInvalid,
            ) => OutcomeClass::Invariant,
        }
    }

    /// The verdict this cause stops an evaluation with.
    fn verdict(self) -> EvaluationVerdict {
        match self.class() {
            OutcomeClass::Language => EvaluationVerdict::Complete(CompletedEvaluation {
                result: ProgramResult::Legacy(LegacyEvaluation::Refused(self)),
            }),
            OutcomeClass::Host => EvaluationVerdict::Obstructed(HostObstruction::Fixed(self)),
            OutcomeClass::Invariant => {
                EvaluationVerdict::Violated(InvariantDiagnostic::Fixed(self))
            }
        }
    }
}

impl EvaluationVerdict {
    /// The prepared consequence of a fixed operation, or the typed cause of
    /// a verdict that prepares nothing, which preparation records with its
    /// class (ruling C016 N2 rule 5a). A bounded read's verdict is not a
    /// fixed preparation: preparation decides it through
    /// `bounded_read_commit::dispose` (flyingrobots/echo#1047), so this
    /// returns no cause for it.
    pub(crate) fn into_fixed_preparation(
        self,
    ) -> Result<FixedPreparation, Option<FixedOperationCause>> {
        match self {
            Self::Complete(CompletedEvaluation {
                result: ProgramResult::Legacy(LegacyEvaluation::Prepared(prepared)),
            }) => Ok(prepared),
            Self::Complete(CompletedEvaluation {
                result: ProgramResult::Legacy(LegacyEvaluation::Refused(cause)),
            })
            | Self::Obstructed(HostObstruction::Fixed(cause))
            | Self::Violated(InvariantDiagnostic::Fixed(cause)) => Err(Some(cause)),
            Self::Complete(CompletedEvaluation {
                result: ProgramResult::BoundedRead(_),
            })
            | Self::Obstructed(HostObstruction::BoundedRead(_))
            | Self::Violated(InvariantDiagnostic::BoundedRead(_)) => Err(None),
        }
    }
}

/// How a descent from a warp to the root failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DescentFailure {
    /// The warp the descent started from has no instance.
    StartWarpMissing,
    /// F3: an ancestor warp named by a stored portal has no instance.
    AncestorWarpMissing,
    /// F4: a cycle, a parentless non-root warp, or a portal that does not
    /// descend to its child.
    Malformed,
    /// B1: reading a portal exhausted the budget.
    BudgetExhausted,
}

impl DescentFailure {
    /// The cause, given what the descent's starting warp was: the warp the
    /// invocation names (F1) or an observed node's warp (F2).
    pub(crate) const fn cause(self, start: FixedOperationCause) -> FixedOperationCause {
        match self {
            Self::StartWarpMissing => start,
            Self::AncestorWarpMissing => FixedOperationCause::AncestorWarpMissing,
            Self::Malformed => FixedOperationCause::MalformedDescent,
            Self::BudgetExhausted => FixedOperationCause::BudgetExhausted,
        }
    }
}

/// A fixed operation's prepared consequence, before preparation attaches the
/// admitted invocation's own evidence.
#[derive(Debug)]
pub(crate) struct FixedPreparation {
    pub(crate) scope: NodeKey,
    pub(crate) declared_footprint: Footprint,
    pub(crate) actual_footprint: Footprint,
    pub(crate) declared_footprint_digest: Hash,
    pub(crate) actual_footprint_digest: Hash,
    pub(crate) consumed_budget: EchoOperationBudgetV1,
    pub(crate) patch: WarpTickPatchV1,
    pub(crate) application_result: Option<EchoOperationApplicationResultV1>,
    pub(crate) result_id: EchoOperationResultIdV1,
    pub(crate) private_evaluation_id: EchoOperationPrivateEvaluationIdV1,
    pub(crate) preparation_id: PreparedEchoOperationIdV1,
}

/// The program parameters both fixed kinds share.
#[derive(Clone, Copy)]
struct AnchoredProgram<'a> {
    installed: &'a InstalledEchoOperation,
    required_node_type: TypeId,
    required_attachment_type: TypeId,
    max_replacement_bytes: u64,
}

/// `AnchoredNodeAttachmentCompareAndSet` behind the common evaluator.
pub(crate) struct CompareAndSetEvaluator<'a>(AnchoredProgram<'a>);

/// `AnchoredNodeAttachmentCreateIfAbsent` behind the common evaluator.
pub(crate) struct CreateIfAbsentEvaluator<'a>(AnchoredProgram<'a>);

impl<'a> CompareAndSetEvaluator<'a> {
    pub(crate) const fn new(
        installed: &'a InstalledEchoOperation,
        required_node_type: TypeId,
        required_attachment_type: TypeId,
        max_replacement_bytes: u64,
    ) -> Self {
        Self(AnchoredProgram {
            installed,
            required_node_type,
            required_attachment_type,
            max_replacement_bytes,
        })
    }
}

impl<'a> CreateIfAbsentEvaluator<'a> {
    pub(crate) const fn new(
        installed: &'a InstalledEchoOperation,
        required_node_type: TypeId,
        required_attachment_type: TypeId,
        max_replacement_bytes: u64,
    ) -> Self {
        Self(AnchoredProgram {
            installed,
            required_node_type,
            required_attachment_type,
            max_replacement_bytes,
        })
    }
}

impl AdmittedEvaluator for CompareAndSetEvaluator<'_> {
    fn evaluate(
        &self,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &FrozenParent<'_>,
    ) -> Result<EvaluationVerdict, InfrastructureFault> {
        let EchoOperationInvocationKind::AnchoredNodeAttachmentCompareAndSet {
            expected_value_digest,
        } = admitted.invocation.kind
        else {
            return Ok(FixedOperationCause::ProgramInvocationKindMismatch.verdict());
        };
        let mode = AnchoredNodeOperationModeV1::CompareAndSet {
            expected_value_digest,
        };
        Ok(evaluate_anchored(self.0, mode, admitted, parent))
    }
}

impl AdmittedEvaluator for CreateIfAbsentEvaluator<'_> {
    fn evaluate(
        &self,
        admitted: &AdmittedEchoOperationInvocation,
        parent: &FrozenParent<'_>,
    ) -> Result<EvaluationVerdict, InfrastructureFault> {
        let EchoOperationInvocationKind::AnchoredNodeAttachmentCreateIfAbsent =
            admitted.invocation.kind
        else {
            return Ok(FixedOperationCause::ProgramInvocationKindMismatch.verdict());
        };
        Ok(evaluate_anchored(
            self.0,
            AnchoredNodeOperationModeV1::CreateIfAbsent,
            admitted,
            parent,
        ))
    }
}

fn evaluate_anchored(
    program: AnchoredProgram<'_>,
    mode: AnchoredNodeOperationModeV1,
    admitted: &AdmittedEchoOperationInvocation,
    parent: &FrozenParent<'_>,
) -> EvaluationVerdict {
    match prepare_anchored(program, mode, admitted, parent) {
        Ok(prepared) => EvaluationVerdict::Complete(CompletedEvaluation {
            result: ProgramResult::Legacy(LegacyEvaluation::Prepared(prepared)),
        }),
        Err(cause) => cause.verdict(),
    }
}

/// The fixed operations' evaluation, in today's order of checks (C007
/// Table 35, step E, after the basis).
fn prepare_anchored(
    program: AnchoredProgram<'_>,
    mode: AnchoredNodeOperationModeV1,
    admitted: &AdmittedEchoOperationInvocation,
    parent: &FrozenParent<'_>,
) -> Result<FixedPreparation, FixedOperationCause> {
    use FixedOperationCause as Cause;
    let AnchoredProgram {
        installed,
        required_node_type,
        required_attachment_type,
        max_replacement_bytes,
    } = program;
    let state = parent.state;
    let replacement_len = u64::try_from(admitted.invocation.replacement_bytes.len())
        .map_err(|_| Cause::ReplacementTooLarge)?;
    if replacement_len > max_replacement_bytes {
        return Err(Cause::ReplacementTooLarge);
    }
    let node = admitted.invocation.node.ok_or(Cause::MissingAnchor)?;
    let mut actual_footprint = Footprint::default();
    let mut budget_meter = EchoOperationBudgetMeterV1::new(admitted.invocation.delegated_budget);
    if let Some(observation) = &admitted.invocation.observation {
        observation.validate_at_execution(
            state,
            parent.basis,
            &mut actual_footprint,
            &mut budget_meter,
        )?;
    }
    let observed_footprint = actual_footprint.clone();
    let descent_stack = operation_descent_stack_with_portal_reads(state, node.warp_id, |portal| {
        if !budget_meter.charge(1, 32, 0) {
            return false;
        }
        actual_footprint.a_read.insert(portal);
        true
    })
    .map_err(|failure| failure.cause(Cause::InvocationWarpMissing))?;
    let store = state.store(&node.warp_id).ok_or(Cause::NodeMissing)?;
    let mut declared_footprint = match mode {
        AnchoredNodeOperationModeV1::CompareAndSet { .. } => {
            anchored_node_compare_and_set_footprint(node, &descent_stack)
        }
        AnchoredNodeOperationModeV1::CreateIfAbsent => {
            anchored_node_create_if_absent_footprint(node, &descent_stack)
        }
    };
    declared_footprint.union_assign(&observed_footprint);
    if !budget_meter.charge(1, 32, 0) {
        return Err(Cause::BudgetExhausted);
    }
    record_node_read(&mut actual_footprint, node);
    let slot = AttachmentKey::node_alpha(node);
    let (out_slots, write_ops) = match mode {
        AnchoredNodeOperationModeV1::CreateIfAbsent => {
            if store.node(&node.local_id).is_some() {
                return Err(Cause::PreconditionMismatch);
            }
            if !budget_meter.charge(1, 32, 0) {
                return Err(Cause::BudgetExhausted);
            }
            actual_footprint.a_read.insert(slot);
            if store.node_attachment(&node.local_id).is_some() {
                return Err(Cause::PreconditionMismatch);
            }
            let write_bytes = 64_u64
                .checked_add(replacement_len)
                .ok_or(Cause::BudgetExhausted)?;
            if !budget_meter.charge(1, 0, write_bytes) {
                return Err(Cause::BudgetExhausted);
            }
            actual_footprint.n_write.insert(node);
            actual_footprint.a_write.insert(slot);
            (
                vec![SlotId::Node(node), SlotId::Attachment(slot)],
                vec![
                    WarpOp::UpsertNode {
                        node,
                        record: NodeRecord {
                            ty: required_node_type,
                        },
                    },
                    WarpOp::SetAttachment {
                        key: slot,
                        value: Some(AttachmentValue::Atom(AtomPayload::new(
                            required_attachment_type,
                            Bytes::from(admitted.invocation.replacement_bytes.clone()),
                        ))),
                    },
                ],
            )
        }
        AnchoredNodeOperationModeV1::CompareAndSet {
            expected_value_digest,
        } => {
            let record = store.node(&node.local_id).ok_or(Cause::NodeMissing)?;
            if record.ty != required_node_type {
                return Err(Cause::NodeTypeMismatch);
            }
            if !budget_meter.charge(1, 32, 0) {
                return Err(Cause::BudgetExhausted);
            }
            actual_footprint.a_read.insert(slot);
            let attachment = store
                .node_attachment(&node.local_id)
                .ok_or(Cause::AttachmentMissing)?;
            let AttachmentValue::Atom(atom) = attachment else {
                return Err(Cause::AttachmentNotAtom);
            };
            if atom.type_id != required_attachment_type {
                return Err(Cause::AttachmentTypeMismatch);
            }
            let current_value_len =
                u64::try_from(atom.bytes.len()).map_err(|_| Cause::BudgetExhausted)?;
            if !budget_meter.charge(1, current_value_len, 0) {
                return Err(Cause::BudgetExhausted);
            }
            if echo_operation_atom_value_digest_v1(atom.type_id, &atom.bytes)
                != expected_value_digest
            {
                return Err(Cause::PreconditionMismatch);
            }
            let write_bytes = 32_u64
                .checked_add(replacement_len)
                .ok_or(Cause::BudgetExhausted)?;
            if !budget_meter.charge(1, 0, write_bytes) {
                return Err(Cause::BudgetExhausted);
            }
            if atom.bytes.as_ref() == admitted.invocation.replacement_bytes.as_slice() {
                // The attachment already holds the replacement, so the
                // operation only reads it. Declaring the write anyway would
                // count the slot as written and make every other basis for
                // it stale. The budget is charged as for a write, so the
                // cost does not tell whether the value was the same.
                // It is the only write this program declares.
                declared_footprint.a_write = crate::AttachmentSet::default();
                (Vec::new(), Vec::new())
            } else {
                actual_footprint.a_write.insert(slot);
                (
                    vec![SlotId::Attachment(slot)],
                    vec![WarpOp::SetAttachment {
                        key: slot,
                        value: Some(AttachmentValue::Atom(AtomPayload::new(
                            required_attachment_type,
                            Bytes::from(admitted.invocation.replacement_bytes.clone()),
                        ))),
                    }],
                )
            }
        }
    };
    let consumed_budget = budget_meter.consumed();
    if actual_footprint != declared_footprint {
        return Err(Cause::FootprintMismatch);
    }
    let mut in_slots = vec![SlotId::Node(node), SlotId::Attachment(slot)];
    in_slots.extend(descent_stack.iter().copied().map(SlotId::Attachment));
    in_slots.extend(observed_footprint.n_read.iter().copied().map(SlotId::Node));
    in_slots.extend(
        observed_footprint
            .a_read
            .iter()
            .copied()
            .map(SlotId::Attachment),
    );
    let patch = WarpTickPatchV1::new(
        parent.policy_id,
        installed.installed_operation_id.as_hash(),
        TickCommitStatus::Committed,
        in_slots,
        out_slots,
        write_ops,
    );
    let declared_footprint_digest = footprint_digest(&declared_footprint);
    let actual_footprint_digest = footprint_digest(&actual_footprint);
    let replacement_value_digest = echo_operation_atom_value_digest_v1(
        required_attachment_type,
        &admitted.invocation.replacement_bytes,
    );
    let application_result = match (
        installed.application_result_projection.as_deref(),
        admitted.invocation.application_input_bytes.as_deref(),
    ) {
        (Some(projection), Some(application_input_bytes)) => Some(
            projection
                .evaluate(application_input_bytes)
                .map_err(Cause::Projection)?,
        ),
        (None, None) => None,
        _ => return Err(Cause::Projection(ProjectionCause::ResultInvalid)),
    };
    let result_id = operation_result_id(
        installed,
        node,
        mode,
        replacement_value_digest,
        patch.digest(),
        application_result.as_ref(),
    );
    let private_evaluation_id = private_evaluation_id_from_parts(
        installed.installed_operation_id,
        installed.program_id,
        admitted.admission_id,
        admitted.invocation_id,
        // The origin basis, as everywhere in the preparation (#837). The
        // receipt binds the parent it committed onto separately.
        admitted.invocation.evaluation_basis.identity(),
        declared_footprint_digest,
        actual_footprint_digest,
        consumed_budget,
        patch.digest(),
        result_id,
        application_result
            .as_ref()
            .map(EchoOperationApplicationResultV1::identity),
    );
    let preparation_id = preparation_id(private_evaluation_id, patch.digest(), result_id);
    Ok(FixedPreparation {
        scope: node,
        declared_footprint,
        actual_footprint,
        declared_footprint_digest,
        actual_footprint_digest,
        consumed_budget,
        patch,
        application_result,
        result_id,
        private_evaluation_id,
        preparation_id,
    })
}

#[cfg(test)]
mod projection_depth_tests;
#[cfg(test)]
mod tests;
