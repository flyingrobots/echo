// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns the O10 abort of a settlement unit (flyingrobots/echo#1087;
//! ruling C016 N2 rule 10, Table 67, and N3).
//!
//! A unit that holds a bounded read and a violator settles nothing: no
//! patch, no parent or frontier advance. Each member keeps the arm Table 67
//! gives it:
//!
//! | Member                                    | Arm                     |
//! | ----------------------------------------- | ----------------------- |
//! | the violator                              | 9, terminal             |
//! | stale before evaluation                   | 5, terminal, kept       |
//! | evaluated Ambyte observation              | 128, pending            |
//! | evaluated fixed preparation               | 129 sub-tag 1, pending  |
//! | fixed language-class result               | 129 sub-tag 2, pending  |
//! | fixed host refusal                        | 2, terminal, kept       |
//! | aperture stop                             | 0 cause 3, pending      |
//!
//! Void members never reach settlement: they are carried forward before it
//! (C014 K3 step 6) and recorded with tag 0 cause 1.

use super::super::action_record::{self, FixedEvidenceV1, PendingArmV1};
use super::super::admitted_evaluator::OutcomeClass;
use super::super::effect_outcome::EchoOperationEffectChargeV1;
use super::*;

/// Whether the unit aborts: it holds a bounded read (decided from the
/// frozen admitted unit, C016 N6-b) or an effect (ruling C021 rule 7), and
/// a violator: a fixed or bounded-read violator, or an effect whose
/// derivation reported an invariant violation.
pub(super) fn aborts(
    unit_holds_bounded_read_or_effect: bool,
    candidates: &[SchedulerEchoOperationCandidateV1],
) -> bool {
    unit_holds_bounded_read_or_effect
        && candidates
            .iter()
            .any(|candidate| match &candidate.preparation {
                EchoOperationPreparationV1::Violated(_) => true,
                EchoOperationPreparationV1::Effect(effect) => matches!(
                    &effect.result,
                    EffectTickResultV1::Refused {
                        arm: EchoOperationEffectArmV1::Violated(_),
                        ..
                    }
                ),
                _ => false,
            })
}

/// Each candidate's arm in the abort record, in the candidates' order
/// (canonical ingress order).
pub(super) fn abort_decisions(
    candidates: Vec<SchedulerEchoOperationCandidateV1>,
) -> Result<Vec<(Hash, Hash, EchoOperationNoCommitDecisionV1)>, EchoOperationCommitErrorV1> {
    candidates
        .into_iter()
        .map(|candidate| {
            Ok((
                candidate.submission_id,
                candidate.ingress_id,
                abort_decision(candidate.preparation)?,
            ))
        })
        .collect()
}

/// One member's arm under an abort (Table 67).
fn abort_decision(
    preparation: EchoOperationPreparationV1,
) -> Result<EchoOperationNoCommitDecisionV1, EchoOperationCommitErrorV1> {
    Ok(match preparation {
        EchoOperationPreparationV1::Void(_) => {
            return Err(EchoOperationCommitErrorV1::VoidCandidateSettled)
        }
        EchoOperationPreparationV1::Violated(violator) => {
            EchoOperationNoCommitDecisionV1::Violated(violator)
        }
        EchoOperationPreparationV1::BoundedRead(prepared) => match &prepared.arm {
            EchoOperationBoundedReadArmV1::RefusedStale { .. } => {
                EchoOperationNoCommitDecisionV1::BoundedRead(prepared)
            }
            EchoOperationBoundedReadArmV1::Failed {
                invocation_id,
                observation,
                coverage,
            }
            | EchoOperationBoundedReadArmV1::RefusedOutsideKeys {
                invocation_id,
                observation,
                coverage,
            } => EchoOperationNoCommitDecisionV1::Pending(PendingArmV1::AbortedAmbyte {
                invocation_id: invocation_id.as_hash(),
                observation: observation.clone(),
                coverage: coverage.clone(),
            }),
            EchoOperationBoundedReadArmV1::ReadOutsideAperture { .. } => {
                EchoOperationNoCommitDecisionV1::ApertureStopAborted
            }
        },
        EchoOperationPreparationV1::Obstructed(obstruction) => {
            let code = obstruction_kind_code(obstruction.kind);
            match action_record::fixed_cause_class(code, obstruction.cause) {
                Some(OutcomeClass::Host) => EchoOperationNoCommitDecisionV1::Fixed(obstruction),
                Some(OutcomeClass::Language) => {
                    EchoOperationNoCommitDecisionV1::Pending(PendingArmV1::AbortedFixedLanguage {
                        code,
                        cause: obstruction.cause,
                        evidence: FixedEvidenceV1::of(&obstruction),
                    })
                }
                // Preparation reports an invariant cause as a violator.
                Some(OutcomeClass::Invariant) | None => {
                    return Err(EchoOperationCommitErrorV1::AttributionIncomplete {
                        decided: 0,
                        entries: 0,
                    })
                }
            }
        }
        EchoOperationPreparationV1::Prepared(prepared) => would_commit(&prepared)?,
        EchoOperationPreparationV1::Effect(effect) => effect_under_abort(*effect),
    })
}

/// An effect member's arm under an abort (ruling C021 rule 7): the
/// violator and a changed package stay terminal; a deferred effect is a key
/// deferral; every evaluated effect is pending with its completed output.
fn effect_under_abort(effect: EchoOperationEffectPreparationV1) -> EchoOperationNoCommitDecisionV1 {
    let EchoOperationEffectPreparationV1 {
        invocation_id,
        admission,
        tariff,
        result,
        ..
    } = effect;
    match result {
        EffectTickResultV1::Deferred => EchoOperationNoCommitDecisionV1::KeyDeferral,
        EffectTickResultV1::Refused { arm, units, .. } if arm.is_kept_under_abort() => {
            EchoOperationNoCommitDecisionV1::Effect(Box::new(EchoOperationEffectResultV1 {
                invocation_id,
                admission,
                arm,
                charge: EchoOperationEffectChargeV1 { tariff, units },
                coordinate: None,
            }))
        }
        EffectTickResultV1::Refused { output, .. } | EffectTickResultV1::Derived { output, .. } => {
            EchoOperationNoCommitDecisionV1::Pending(PendingArmV1::AbortedEffect {
                invocation_id,
                admission,
                output,
            })
        }
    }
}

/// A candidate that would have committed: a bounded read's observation (128,
/// every read covered, so no coverage evidence) or a fixed preparation (129
/// sub-tag 1).
fn would_commit(
    prepared: &PreparedEchoOperationV1,
) -> Result<EchoOperationNoCommitDecisionV1, EchoOperationCommitErrorV1> {
    if let Some(evaluation) = prepared.bounded_read_evaluation() {
        // `dispose` decides an unobservable run as a violation.
        let observation = evaluation.observation().map_err(|_| {
            EchoOperationCommitErrorV1::AttributionIncomplete {
                decided: 0,
                entries: 0,
            }
        })?;
        return Ok(EchoOperationNoCommitDecisionV1::Pending(
            PendingArmV1::AbortedAmbyte {
                invocation_id: prepared.invocation_id().as_hash(),
                observation: observation.encode(),
                coverage: Vec::new(),
            },
        ));
    }
    Ok(EchoOperationNoCommitDecisionV1::Pending(
        PendingArmV1::AbortedWouldCommit {
            preparation_id: prepared.preparation_id().as_hash(),
            private_evaluation_id: prepared.private_evaluation_id().as_hash(),
            prepared_result_id: prepared.result_id().as_hash(),
            prepared_patch_digest: prepared.prepared_patch_digest(),
            evidence: FixedEvidenceV1 {
                package_id: prepared.package_id().as_hash(),
                installed_operation_id: prepared.installed_operation_id().as_hash(),
                admission_policy_id: prepared.invocation_admission_policy_id(),
                maximum_budget: prepared.invocation_admission_maximum_budget(),
                admission_id: prepared.invocation_admission_id().as_hash(),
                invocation_id: prepared.invocation_id().as_hash(),
                evaluation_basis_id: prepared.evaluation_basis().identity().as_hash(),
            },
        },
    ))
}
