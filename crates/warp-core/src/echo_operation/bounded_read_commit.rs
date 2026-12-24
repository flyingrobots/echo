// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns what preparation does with a bounded read's verdict
//! (flyingrobots/echo#1047): ruling C014 K3, step 4's classification and
//! step 6's per-candidate decision, and the read-only preparation that the
//! one Action-batch authority commits with an empty patch (C003, C014 K5).
//!
//! K3's steps and where each one is implemented:
//! 1. Admission: public invocation admission (flyingrobots/echo#1081), in
//!    the order of C009 "Admission" and C016 N10, before the Action is
//!    ingested; recovery re-admits through the same function.
//! 2. Stale: `prepare_operation_through_v1`'s exact-basis check refuses a
//!    candidate whose basis is not the parent before its evaluator is called
//!    (`BasisChanged`). A bounded read names no anchor, so the
//!    dependency-scoped path (#837) never applies to it.
//! 3. Selection: a bounded read reserves nothing (K6). Its preparation
//!    declares an empty footprint, so the batch authority's footprint
//!    comparison never defers or rejects it.
//! 4. Evaluation: `BoundedReadEvaluator` on the frozen parent, then
//!    [`dispose`]. The evaluator checks the C009 capability before any step
//!    (flyingrobots/echo#1082); a missing one is the violation
//!    `CapabilityNotGranted`, which reaches step 5.
//! 5. Unit: a violation is reported as [`BoundedReadDisposition::Violated`]
//!    and prepared as `EchoOperationPreparationV1::Violated`; the one
//!    Action-batch authority aborts its unit (O10; ruling C016 Table 67).
//!    [`dispose`] decides F5 here, on the completed run: a charge above the
//!    admitted bound `U` is `ChargeExceedsBound`, and a charge that
//!    overflows is `ChargeOverflow` (spec Section 4.3).
//! 6. Per candidate: [`dispose`] decides `Failed` with its coverage evidence,
//!    `RefusedOutsideKeys` (K1), or `Commit`; capacity always fits (O5). The
//!    D8 check (charge against `B`) needs the charge of
//!    flyingrobots/echo#1053 and the check of flyingrobots/echo#1083.
//! 7. Publication: the batch authority's commit, under the host's mode (C004).
//!
//! Only `Commit` reaches settlement as a prepared consequence. `Void` is
//! prepared as `EchoOperationPreparationV1::Void`: the scheduler carries it
//! forward unsettled and it stays pending with nothing recorded (step 6;
//! C003 Table 22, "Void only"), and a unit with nothing to settle makes no
//! commit. `Failed`, `RefusedOutsideKeys` and the aperture stop are prepared
//! as their arms of ruling C016 Table 66 ([`terminal_arm`]), which a unit
//! that commits records with a Commit coordinate and a unit that does not
//! records in its attempt record (flyingrobots/echo#1065). `Violated` is
//! prepared as `EchoOperationPreparationV1::Violated` with its violation of
//! ruling C016 N2 rule 6 ([`violation_record`]), and its unit aborts
//! (flyingrobots/echo#1087).

use super::admitted_evaluator::{
    CompletedEvaluation, EvaluationVerdict, FixedPreparation, FrozenParent, HostObstruction,
    InfrastructureFault, InvariantDiagnostic, ProgramResult,
};
use super::bounded_read_evaluator::{
    BoundedReadEvaluation, BoundedReadObstruction, BoundedReadOutcome, BoundedReadViolation,
    ObservationUnavailable, OperationalLimit, RecordedRead,
};
use super::*;

/// Domain of a committed bounded read's result identity.
const BOUNDED_READ_RESULT_ID_DOMAIN: &[u8] = b"echo:operation-bounded-read-result:v1\0";

/// The receipt scope of a bounded read (C006): `NodeKey { R, NodeId(I) }`,
/// with `R` the root warp of the writer head's worldline and `I` the
/// invocation identity. It is never dereferenced, never a dependency and
/// never a key; its bytes may equal a real node's key.
pub(crate) fn synthetic_scope(
    root_warp: crate::WarpId,
    invocation_id: EchoOperationInvocationIdV1,
) -> NodeKey {
    NodeKey {
        warp_id: root_warp,
        local_id: crate::NodeId(invocation_id.as_hash()),
    }
}

/// The operational limits a bounded read runs under: on each axis the
/// delegated budget constrains, the minimum of the installed operation's
/// effective ceilings (C006 rule 6) and the invocation's delegated budget,
/// the rule effect programs apply (`edict_effects/frame.rs`,
/// `EffectFrame` setup: `max_steps.min(budget.steps())`). An operational
/// limit reached under them voids the attempt (C005 Table 27 row 3; C007
/// M7), so a committed read never consumes more than it was delegated.
pub(crate) fn effective_ceilings(
    program: &EchoOperationBoundedReadProgramV1,
    admitted: &AdmittedEchoOperationInvocation,
) -> EchoOperationBoundedReadCeilingsV1 {
    let installed = program.ceilings();
    let delegated = admitted.invocation.delegated_budget;
    EchoOperationBoundedReadCeilingsV1::new(
        installed.steps().min(delegated.steps()),
        installed.allocated_bytes(),
        installed.output_bytes(),
        installed.reads(),
        installed.read_bytes().min(delegated.read_bytes()),
    )
}

/// C014 K1 with K2: a recorded read is covered exactly when its
/// `(warp, node)` pair is in the admitted read aperture. The requested type
/// is not part of the relation, an absent read is covered by the same rule,
/// and no slot key covers it.
pub(crate) fn covers(aperture: &[NodeKey], read: &RecordedRead) -> bool {
    aperture.contains(&read.address)
}

/// The recorded reads that the aperture does not cover: the coverage
/// evidence of C014 K4. Where it is recorded is open (K4; flyingrobots/echo#1065
/// for `Failed`, flyingrobots/echo#1054 and flyingrobots/echo#1087 for an
/// `Aborted` candidate).
fn uncovered(aperture: &[NodeKey], evaluation: &BoundedReadEvaluation) -> Vec<RecordedRead> {
    evaluation
        .reads
        .iter()
        .filter(|read| !covers(aperture, read))
        .copied()
        .collect()
}

/// What preparation does with one bounded read's verdict (C014 K3, steps 4
/// and 6).
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "moved once into preparation; boxing here would add an allocation"
)]
pub(crate) enum BoundedReadDisposition {
    /// A complete successful observation with every dependency covered:
    /// committed by the batch authority with an empty patch (K5).
    Commit {
        preparation: FixedPreparation,
        evaluation: BoundedReadEvaluation,
    },
    /// A complete failed observation: `Failed`, with its coverage evidence
    /// beside it (K4). Not committed (C003).
    Failed {
        evaluation: BoundedReadEvaluation,
        uncovered: Vec<RecordedRead>,
    },
    /// A complete successful observation with an uncovered dependency (K1).
    /// No public v0 path produces one; the check is defensive (K3).
    RefusedOutsideKeys {
        evaluation: BoundedReadEvaluation,
        uncovered: Vec<RecordedRead>,
    },
    /// A host stop at evaluation, `ReadOutsideAperture` among them (C007):
    /// no observation and no charge.
    Obstructed(BoundedReadObstruction),
    /// A violation: it replaces the observation and aborts the unit (O10).
    Violated(BoundedReadViolation),
    /// A candidate-local infrastructure interruption: `Void`, pending.
    Void(
        #[allow(
            dead_code,
            reason = "the limit is diagnostic; a void attempt records nothing"
        )]
        OperationalLimit,
    ),
}

/// Decides one bounded read's verdict (C014 K3, step 4's classes and step
/// 6's per-candidate decision).
pub(crate) fn dispose(
    installed: &InstalledEchoOperation,
    admitted: &AdmittedEchoOperationInvocation,
    parent: &FrozenParent<'_>,
    verdict: Result<EvaluationVerdict, InfrastructureFault>,
) -> BoundedReadDisposition {
    let evaluation = match verdict {
        Err(InfrastructureFault::OperationalLimit(limit)) => {
            return BoundedReadDisposition::Void(limit)
        }
        Ok(EvaluationVerdict::Obstructed(HostObstruction::BoundedRead(obstruction))) => {
            return BoundedReadDisposition::Obstructed(obstruction)
        }
        Ok(EvaluationVerdict::Violated(InvariantDiagnostic::BoundedRead(violation))) => {
            return BoundedReadDisposition::Violated(violation)
        }
        Ok(EvaluationVerdict::Complete(CompletedEvaluation {
            result: ProgramResult::BoundedRead(evaluation),
        })) => evaluation,
        // A fixed operation's verdict from the bounded-read evaluator breaks
        // Echo's own construction.
        Ok(
            EvaluationVerdict::Complete(CompletedEvaluation {
                result: ProgramResult::Legacy(_),
            })
            | EvaluationVerdict::Obstructed(HostObstruction::Fixed(_))
            | EvaluationVerdict::Violated(InvariantDiagnostic::Fixed(_)),
        ) => {
            return BoundedReadDisposition::Violated(BoundedReadViolation::Program(
                crate::edict_pure::EvaluationError::InvalidArtifact,
            ))
        }
    };
    // F5 and the charge's representability, on the completed run (spec
    // Section 4.3; C005): before coverage, which settlement decides.
    if let Some(violation) = completed_run_violation(installed, &evaluation) {
        return BoundedReadDisposition::Violated(violation);
    }
    let aperture = admitted
        .invocation
        .read_aperture()
        // The fault witness's uncovered read (test builds only).
        .filter(|_| !effect_tick::injected_uncovered_read(admitted.invocation_id.as_hash()))
        .map_or(&[][..], |aperture| aperture.entries());
    let uncovered = uncovered(aperture, &evaluation);
    let BoundedReadOutcome::Value(output) = &evaluation.outcome else {
        return BoundedReadDisposition::Failed {
            evaluation,
            uncovered,
        };
    };
    if !uncovered.is_empty() {
        return BoundedReadDisposition::RefusedOutsideKeys {
            evaluation,
            uncovered,
        };
    }
    // D8 (the charge against `B`) is decided here once the charge exists
    // (flyingrobots/echo#1053, flyingrobots/echo#1083). Capacity always fits:
    // a bounded read has no effect occurrences (O5).
    let preparation = read_only_preparation(installed, admitted, parent, &evaluation, output);
    BoundedReadDisposition::Commit {
        preparation,
        evaluation,
    }
}

/// The violation of a completed run, if it has one: the charge overflows
/// (`ChargeOverflow`), or it exceeds the admitted bound `U` (F5,
/// `ChargeExceedsBound`, with the completed charge and `U`; the oracle's
/// `if self.charge > bound`). A run whose observation Echo cannot build for
/// another reason is outside the profile (C015; C016 Table 68,
/// `NotInProfile`): `Program` code 5, `UnsupportedProgram`.
fn completed_run_violation(
    installed: &InstalledEchoOperation,
    evaluation: &BoundedReadEvaluation,
) -> Option<BoundedReadViolation> {
    let EchoOperationProgram::BoundedRead(program) = &installed.program else {
        return Some(BoundedReadViolation::Program(
            crate::edict_pure::EvaluationError::InvalidArtifact,
        ));
    };
    let charge = match evaluation.observation_charge() {
        Ok(charge) => charge,
        Err(ObservationUnavailable::ChargeUnavailable) => {
            return Some(BoundedReadViolation::ChargeOverflow)
        }
        Err(
            ObservationUnavailable::OutputNotBytes
            | ObservationUnavailable::RequirementNotOneComparison
            | ObservationUnavailable::NoFailingEvent,
        ) => {
            return Some(BoundedReadViolation::Program(
                crate::edict_pure::EvaluationError::UnsupportedProgram,
            ))
        }
    };
    let bound = program.semantic_bound();
    (charge > bound).then_some(BoundedReadViolation::ChargeExceedsBound { charge, bound })
}

/// A bounded read's violation as ruling C016 N2 rule 6 records it.
pub(crate) fn violation_record(violation: BoundedReadViolation) -> EchoOperationViolationV1 {
    use crate::edict_pure::EvaluationError as E;
    match violation {
        BoundedReadViolation::CapabilityNotGranted { capability } => {
            EchoOperationViolationV1::CapabilityNotGranted {
                capability: match capability {
                    super::bounded_read::ReadCapability::ReadAtoms => {
                        EchoOperationViolationCapabilityV1::ReadAtoms
                    }
                },
            }
        }
        BoundedReadViolation::AdapterExceededBound {
            site,
            address,
            delivered,
            maximum,
            breach_hash,
        } => EchoOperationViolationV1::AdapterExceededBound {
            site,
            maximum,
            address,
            delivered,
            breach_hash,
        },
        BoundedReadViolation::ChargeExceedsBound { charge, bound } => {
            EchoOperationViolationV1::ChargeExceedsBound { charge, bound }
        }
        BoundedReadViolation::ChargeOverflow => EchoOperationViolationV1::ChargeOverflow,
        BoundedReadViolation::BasisMismatch => EchoOperationViolationV1::BasisMismatch,
        BoundedReadViolation::Program(error) => {
            let (error, detail) = match error {
                E::PackageTooLarge => (1, None),
                E::InputTooLarge => (2, None),
                E::PackageIdentityMismatch => (3, None),
                E::UnsupportedProgram => (5, None),
                E::DuplicateOutgoingEdge => (6, None),
                E::UnmappedFailure(text) => (7, Some(text)),
                E::InvalidInput => (
                    8,
                    Some("the input does not fit the program's input type".to_owned()),
                ),
                E::InputConstraintFailed(text) => (9, Some(text)),
                // Operational limits are void and never reach here (rule
                // 6); one that does is Echo's own construction failing.
                E::InvalidArtifact
                | E::StepBudgetExceeded
                | E::AllocationBudgetExceeded
                | E::HostAllocationFailed
                | E::OutputBudgetExceeded => (4, None),
            };
            EchoOperationViolationV1::Program {
                error,
                detail: detail.map(|text| action_record::truncated_detail(&text).to_owned()),
            }
        }
    }
}

/// The prepared consequence of a successful bounded read: an empty patch, an
/// empty footprint (it reserves nothing, K6) and the synthetic scope.
fn read_only_preparation(
    installed: &InstalledEchoOperation,
    admitted: &AdmittedEchoOperationInvocation,
    parent: &FrozenParent<'_>,
    evaluation: &BoundedReadEvaluation,
    output: &[u8],
) -> FixedPreparation {
    let scope = synthetic_scope(parent.state.root().warp_id, admitted.invocation_id);
    let declared_footprint = Footprint::default();
    let actual_footprint = Footprint::default();
    let declared_footprint_digest = footprint_digest(&declared_footprint);
    let actual_footprint_digest = footprint_digest(&actual_footprint);
    // Echo's operational counters, which the vector budget has always
    // recorded; never the semantic charge (flyingrobots/echo#1053).
    let consumed_budget = evaluation
        .internal
        .map_or(EchoOperationBudgetV1::new(0, 0, 0), |internal| {
            EchoOperationBudgetV1::new(internal.steps, internal.read_bytes, 0)
        });
    let patch = WarpTickPatchV1::new(
        parent.policy_id,
        installed.installed_operation_id.as_hash(),
        TickCommitStatus::Committed,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    let mut hasher = Hasher::new();
    hasher.update(BOUNDED_READ_RESULT_ID_DOMAIN);
    hasher.update(&installed.installed_operation_id.as_hash());
    hasher.update(&admitted.invocation_id.as_hash());
    hasher.update(
        &u64::try_from(output.len())
            .unwrap_or(u64::MAX)
            .to_le_bytes(),
    );
    hasher.update(output);
    hasher.update(&patch.digest());
    let result_id = EchoOperationResultIdV1(hasher.finalize().into());
    let private_evaluation_id = private_evaluation_id_from_parts(
        installed.installed_operation_id,
        installed.program_id,
        admitted.admission_id,
        admitted.invocation_id,
        admitted.invocation.evaluation_basis.identity(),
        declared_footprint_digest,
        actual_footprint_digest,
        consumed_budget,
        patch.digest(),
        result_id,
        None,
    );
    let preparation_id = preparation_id(private_evaluation_id, patch.digest(), result_id);
    FixedPreparation {
        scope,
        declared_footprint,
        actual_footprint,
        declared_footprint_digest,
        actual_footprint_digest,
        consumed_budget,
        patch,
        application_result: None,
        result_id,
        private_evaluation_id,
        preparation_id,
    }
}

/// The terminal arm of a disposition that does not commit (ruling C016,
/// Table 66): `Failed` (tag 6) and `RefusedOutsideKeys` (tag 7) with their
/// observation and coverage evidence, and the aperture stop (tag 8). `None`
/// for a violation, an input refusal at evaluation (admission and
/// evaluation disagree about one shared check: a violation, C016 N2 rule 6)
/// and a run whose observation Echo cannot build: each is the O10 abort of
/// flyingrobots/echo#1087.
pub(crate) fn terminal_arm(
    admitted: &AdmittedEchoOperationInvocation,
    disposition: BoundedReadDisposition,
) -> Option<EchoOperationBoundedReadPreparationV1> {
    let coverage = |uncovered: &[RecordedRead]| {
        uncovered
            .iter()
            .map(|read| EchoOperationCoverageEntryV1 {
                address: read.address,
                requested_type: read.atom_type,
            })
            .collect::<Vec<_>>()
    };
    match disposition {
        BoundedReadDisposition::Failed {
            evaluation,
            uncovered,
        } => {
            let observation = evaluation.observation().ok()?;
            Some(EchoOperationBoundedReadPreparationV1 {
                arm: EchoOperationBoundedReadArmV1::Failed {
                    invocation_id: admitted.invocation_id,
                    observation: observation.encode(),
                    coverage: coverage(&uncovered),
                },
                observation: Some(observation),
            })
        }
        BoundedReadDisposition::RefusedOutsideKeys {
            evaluation,
            uncovered,
        } => {
            let observation = evaluation.observation().ok()?;
            Some(EchoOperationBoundedReadPreparationV1 {
                arm: EchoOperationBoundedReadArmV1::RefusedOutsideKeys {
                    invocation_id: admitted.invocation_id,
                    observation: observation.encode(),
                    coverage: coverage(&uncovered),
                },
                observation: Some(observation),
            })
        }
        BoundedReadDisposition::Obstructed(BoundedReadObstruction::ReadOutsideAperture {
            address,
        }) => {
            let aperture = admitted
                .invocation
                .read_aperture()
                .map_or(&[][..], |aperture| aperture.entries());
            Some(EchoOperationBoundedReadPreparationV1 {
                arm: EchoOperationBoundedReadArmV1::ReadOutsideAperture {
                    invocation_id: admitted.invocation_id,
                    evaluation_basis_id: admitted.invocation.evaluation_basis.identity(),
                    input_digest: action_record::operation_input_digest(
                        admitted
                            .invocation
                            .application_input_bytes()
                            .unwrap_or_default(),
                    ),
                    aperture_digest: action_record::aperture_digest(aperture),
                    address,
                },
                observation: None,
            })
        }
        BoundedReadDisposition::Violated(_)
        | BoundedReadDisposition::Commit { .. }
        | BoundedReadDisposition::Void(_) => None,
    }
}
