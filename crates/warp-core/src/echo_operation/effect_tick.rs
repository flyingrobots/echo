// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns an effect Action's passage through a Tick before
//! settlement (flyingrobots/echo#1258; rulings C021 and C023): the
//! evaluation of a selected effect on the frozen parent, the typed result
//! that settlement receives, and the test fault that drives the C021 rule 8
//! witness.

#![cfg_attr(
    not(any(test, feature = "trusted_runtime")),
    allow(dead_code, reason = "effects run only in the trusted runtime's Tick")
)]

use super::effect_outcome::EchoOperationEffectArmV1;
#[cfg(feature = "trusted_runtime")]
use super::effect_outcome::{
    EchoOperationEffectDerivationKindV1, EchoOperationEffectDerivationRefusalV1,
    EchoOperationEffectEvaluationRefusalV1, EchoOperationEffectEvaluationStageV1,
    EchoOperationEffectFailedObservationV1,
};
#[cfg(feature = "trusted_runtime")]
use super::{
    action_record, AdmittedEchoOperationInvocation, EchoOperationEvaluationBasisV1,
    InstalledEchoOperation,
};
use super::{Footprint, Hash, WarpTickPatchV1};
use crate::edict_effects::DeclaredEffectKeys;

/// An effect member as settlement receives it: its selected keys, its
/// identity, its tariff and what the Tick's effect pass produced for it.
#[derive(Clone, Debug)]
pub struct EchoOperationEffectPreparationV1 {
    pub(crate) keys: DeclaredEffectKeys,
    pub(crate) invocation_id: Hash,
    pub(crate) admission: super::effect_outcome::EchoOperationEffectAdmissionV1,
    pub(crate) tariff: String,
    pub(crate) result: EffectTickResultV1,
}

/// What the effect pass produced for one effect.
#[derive(Clone, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "moved once from the effect pass to settlement; boxing would add an allocation"
)]
pub(crate) enum EffectTickResultV1 {
    /// Deferred under D3 by an earlier holding; never evaluated.
    Deferred,
    /// Selected, evaluated and derived; settlement checks coverage and
    /// capacity.
    Derived {
        patch: WarpTickPatchV1,
        footprint: Footprint,
        output: Vec<u8>,
        units: u64,
    },
    /// Selected, and refused before a patch: an evaluation or derivation
    /// refusal, a violation, or a changed package.
    Refused {
        arm: EchoOperationEffectArmV1,
        units: Option<u64>,
        output: Vec<u8>,
    },
}

impl EffectTickResultV1 {
    /// Whether the effect was refused stale before selection: it reserves
    /// nothing and is never evaluated.
    pub(crate) const fn is_stale(&self) -> bool {
        matches!(
            self,
            Self::Refused {
                arm: EchoOperationEffectArmV1::RefusedStale { .. },
                ..
            }
        )
    }

    /// The refusal of an effect whose installed package changed or left
    /// since admission.
    pub(crate) const fn package_changed() -> Self {
        Self::Refused {
            arm: EchoOperationEffectArmV1::PackageChanged,
            units: Some(0),
            output: Vec::new(),
        }
    }

    /// The refusal of an effect whose claimed basis is not the deciding
    /// parent.
    pub(crate) const fn stale(evaluation_basis_id: Hash) -> Self {
        Self::Refused {
            arm: EchoOperationEffectArmV1::RefusedStale {
                evaluation_basis_id,
            },
            units: Some(0),
            output: Vec::new(),
        }
    }
}

// The C021 rule 8 fault witness lives in a test-only file, so this
// production source declares no global state.
#[cfg(all(test, feature = "trusted_runtime"))]
#[path = "effect_tick_faults.rs"]
mod faults;
#[cfg(all(test, feature = "trusted_runtime"))]
pub(crate) use faults::{
    clear_settlement_faults_for_test, inject_footprint_mismatch_for_test,
    inject_host_allocation_failure_for_test, inject_outside_keys_for_test,
    inject_oversized_patch_for_test,
};
#[cfg(all(test, feature = "trusted_runtime"))]
use faults::{
    injected_footprint_mismatch, injected_host_allocation_failure, injected_outside_keys,
    injected_oversized_patch,
};

#[cfg(all(test, feature = "trusted_runtime"))]
use faults::injected_effect_arm;
#[cfg(all(test, feature = "trusted_runtime"))]
pub(crate) use faults::{
    inject_effect_arm_for_test, inject_fixed_cause_for_test, inject_fixed_invariant_for_test,
    inject_mislabel_for_test, inject_uncovered_read_for_test, injected_fixed_cause,
    injected_fixed_invariant, injected_mislabel, injected_uncovered_read,
};

/// No effect arm fault outside the fault witness's tests.
#[cfg(all(not(test), feature = "trusted_runtime"))]
const fn injected_effect_arm(_invocation: Hash) -> Option<EchoOperationEffectArmV1> {
    None
}

/// No fixed invariant fault outside the fault witness's tests.
#[cfg(not(all(test, feature = "trusted_runtime")))]
pub(crate) const fn injected_fixed_invariant(_invocation: Hash) -> bool {
    false
}

/// No fixed cause fault outside the fault witness's tests.
#[cfg(not(all(test, feature = "trusted_runtime")))]
pub(crate) const fn injected_fixed_cause(
    _invocation: Hash,
) -> Option<super::admitted_evaluator::FixedOperationCause> {
    None
}

/// No mislabelled member outside the fault witness's tests.
#[cfg(not(all(test, feature = "trusted_runtime")))]
pub(crate) const fn injected_mislabel(
    _invocation: Hash,
) -> Option<super::EchoOperationObstructionKindV1> {
    None
}

/// No uncovered read fault outside the fault witness's tests.
#[cfg(not(all(test, feature = "trusted_runtime")))]
pub(crate) const fn injected_uncovered_read(_invocation: Hash) -> bool {
    false
}

#[cfg(all(not(test), feature = "trusted_runtime"))]
const fn injected_footprint_mismatch(_invocation: Hash) -> bool {
    false
}

#[cfg(all(not(test), feature = "trusted_runtime"))]
const fn injected_host_allocation_failure(_invocation: Hash) -> bool {
    false
}

#[cfg(all(not(test), feature = "trusted_runtime"))]
const fn injected_outside_keys(_invocation: Hash) -> bool {
    false
}

#[cfg(all(not(test), feature = "trusted_runtime"))]
const fn injected_oversized_patch(_invocation: Hash) -> bool {
    false
}

/// A receipt's units are the frame's `ambyte-tariff/3` charge of the
/// authored evaluation (derivation is host work, not an authored event).
/// A charge that overflowed `u64` is above every ceiling: this refusal
/// records overflow without inventing a numeric charge.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn overflowed_tariff_refusal(
    observation: EchoOperationEffectFailedObservationV1,
) -> EffectTickResultV1 {
    evaluation_refused(
        EchoOperationEffectEvaluationStageV1::Evaluation,
        &crate::edict_effects::EffectFrameError::BudgetExceeded,
        None,
        Some(observation),
    )
}

/// What a failed authored evaluation keeps (Table 11, flyingrobots/echo#1290):
/// the digest of its recorded read footprint and of the intents it staged.
/// `staged` is never published.
#[cfg(feature = "trusted_runtime")]
fn kept_observation(
    frame: &crate::edict_effects::EffectEvaluationFrame<'_>,
    staged: &[crate::edict_effects::EffectMutation],
) -> EchoOperationEffectFailedObservationV1 {
    EchoOperationEffectFailedObservationV1 {
        reads_digest: super::footprint_digest(frame.footprint()),
        staged_digest: crate::edict_effects::staged_proposal_digest(staged),
        // The count ceiling (`EFFECT_COUNT_CEILING_V1`) is far below `u32::MAX`.
        // A count above it is refused as it is staged, so this never saturates.
        staged_count: u32::try_from(staged.len()).unwrap_or(u32::MAX),
    }
}

#[cfg(feature = "trusted_runtime")]
fn evaluation_refused(
    stage: EchoOperationEffectEvaluationStageV1,
    error: &impl core::fmt::Debug,
    units: Option<u64>,
    observation: Option<EchoOperationEffectFailedObservationV1>,
) -> EffectTickResultV1 {
    EffectTickResultV1::Refused {
        arm: evaluation_refusal_arm(stage, error, observation),
        units,
        output: Vec::new(),
    }
}

#[cfg(feature = "trusted_runtime")]
fn evaluation_refusal_arm(
    stage: EchoOperationEffectEvaluationStageV1,
    error: &impl core::fmt::Debug,
    observation: Option<EchoOperationEffectFailedObservationV1>,
) -> EchoOperationEffectArmV1 {
    EchoOperationEffectArmV1::EvaluationRefused(EchoOperationEffectEvaluationRefusalV1 {
        stage,
        detail: action_record::truncated_detail(&format!("{error:?}")).to_owned(),
        observation,
    })
}

/// Evaluates one selected effect on the frozen parent `frontier` at `basis`
/// and derives its proposal, with the parameters of ruling C023: the
/// aperture and range edge types from `keys`, the edge cap, absent-node type
/// and limits from the installed effect host policy. Nothing is applied.
///
/// `installed` is the package installed now; `None`, or a package that is no
/// longer a profiled effect under an effect host policy, refuses this effect
/// alone as `PackageChanged`, never its Tick.
#[cfg(feature = "trusted_runtime")]
pub(crate) fn evaluate_tick_effect_v1(
    frontier: &crate::WorldlineFrontier,
    installed: Option<&InstalledEchoOperation>,
    admitted: &AdmittedEchoOperationInvocation,
    keys: &DeclaredEffectKeys,
    basis: EchoOperationEvaluationBasisV1,
    policy_id: u32,
) -> Result<EffectTickResultV1, super::EchoOperationCommitErrorV1> {
    let changed = EffectTickResultV1::package_changed();
    let Some(installed) = installed else {
        return Ok(changed);
    };
    let (Some(program), Some(host)) = (
        installed
            .program
            .as_effect_program()
            .filter(|program| program.has_profile_metadata()),
        installed.admission_policy.effect_host_policy(),
    ) else {
        return Ok(changed);
    };
    let Some(input) = admitted.invocation.application_input_bytes() else {
        return Ok(changed);
    };
    if let Some(arm) = injected_effect_arm(admitted.invocation_id.as_hash()) {
        return Ok(EffectTickResultV1::Refused {
            arm,
            units: Some(0),
            output: Vec::new(),
        });
    }
    let mut run = Evaluation {
        frontier,
        installed,
        admitted,
        basis,
        policy_id,
        remaining: admitted.invocation.delegated_budget(),
        limits: host.limits(),
    };
    if let Some(stages) = &installed.admission_policy.sequence {
        return run.sequence(input, program, stages);
    }
    run.evaluate(program, input, keys, Purpose::Effect)
}

#[cfg(feature = "trusted_runtime")]
mod sequence;
#[cfg(feature = "trusted_runtime")]
use sequence::Purpose;
#[cfg(feature = "trusted_runtime")]
struct Evaluation<'a> {
    frontier: &'a crate::WorldlineFrontier,
    installed: &'a InstalledEchoOperation,
    admitted: &'a AdmittedEchoOperationInvocation,
    basis: EchoOperationEvaluationBasisV1,
    policy_id: u32,
    remaining: super::EchoOperationBudgetV1,
    limits: crate::edict_pure::EvaluationLimits,
}
#[cfg(feature = "trusted_runtime")]
impl Evaluation<'_> {
    fn evaluate(
        &mut self,
        program: &crate::edict_effects::EffectProgram,
        input: &[u8],
        keys: &DeclaredEffectKeys,
        purpose: Purpose,
    ) -> Result<EffectTickResultV1, super::EchoOperationCommitErrorV1> {
        use crate::edict_effects::{EffectEvaluationFrame, EffectRangeReadSession};
        use EchoOperationEffectEvaluationStageV1 as Stage;
        let Self {
            frontier,
            installed,
            admitted,
            basis,
            policy_id,
            remaining: budget,
            limits,
        } = *self;
        let Some(host) = installed.admission_policy.effect_host_policy() else {
            return Ok(EffectTickResultV1::package_changed());
        };
        let host_fault = || super::EchoOperationCommitErrorV1::EffectHostAllocationFailed {
            invocation_id: admitted.invocation_id.as_hash(),
        };
        let reads = EffectRangeReadSession::new(
            frontier,
            &keys.range_edge_types(),
            host.max_range_edges(),
            budget,
        );
        let frame = EffectEvaluationFrame::at_parent(
            reads,
            limits,
            basis,
            admitted.evaluation_authority.clone(),
        )
        .and_then(|frame| frame.with_footprint_law(program.footprint_law().clone()));
        let mut frame = match frame {
            Ok(frame) => frame,
            Err(error) => return Ok(evaluation_refused(Stage::Setup, &error, Some(0), None)),
        };
        let evaluated = if injected_host_allocation_failure(admitted.invocation_id.as_hash()) {
            Err(crate::edict_effects::EffectFrameError::Read(
                crate::edict_effects::EffectRangeReadError::HostAllocationFailed,
            ))
        } else {
            frame
                .evaluate_effect(program, input, &keys.node_aperture(host.absent_node_type()))
                .map(|_| ())
        };
        if let Err(error) = evaluated {
            if is_host_fault(&error) {
                return Err(host_fault());
            }
            let observation = kept_observation(&frame, frame.failed_staging());
            return Ok(match frame.tariff_charge() {
                Some(units) => {
                    evaluation_refused(Stage::Evaluation, &error, Some(units), Some(observation))
                }
                None => overflowed_tariff_refusal(observation),
            });
        }
        let Some(units) = frame.tariff_charge() else {
            return Ok(overflowed_tariff_refusal(kept_observation(
                &frame,
                frame.buffered_mutations(),
            )));
        };
        // An ensure of an existing fact may derive an empty patch. Enforce
        // read-only execution before derivation erases that distinction.
        if matches!(purpose, Purpose::Observation) && !frame.buffered_mutations().is_empty() {
            return Ok(evaluation_refused(
                Stage::Evaluation,
                &"observation stages must be read-only",
                Some(units),
                Some(kept_observation(&frame, frame.buffered_mutations())),
            ));
        }
        let cap = usize::try_from(host.limits().max_allocated_bytes).unwrap_or(usize::MAX);
        self.limits.max_allocated_bytes = limits
            .max_allocated_bytes
            .saturating_sub(frame.allocated_bytes());
        let completed = match frame.into_effect_evaluation(cap) {
            Ok(completed) => completed,
            Err(crate::edict_effects::EffectCompletionError::ReadImage(
                crate::edict_effects::EffectReadImageError::HostAllocationFailed,
            )) => return Err(host_fault()),
            Err(error) => {
                return Ok(evaluation_refused(
                    Stage::Completion,
                    &error,
                    Some(units),
                    None,
                ))
            }
        };
        let output = completed.output().to_vec();
        let invocation = admitted.invocation_id.as_hash();
        let derived = crate::edict_effects::derive::derive(
            frontier.state(),
            program,
            completed,
            budget,
            policy_id,
            installed.identity(),
            invocation,
        );
        let refusal = |kind, detail: String, units| {
            let refusal = EchoOperationEffectDerivationRefusalV1 {
                kind: EchoOperationEffectDerivationKindV1::from(kind),
                detail,
            };
            EffectTickResultV1::Refused {
                arm: if refusal.is_violation() {
                    EchoOperationEffectArmV1::Violated(refusal)
                } else {
                    EchoOperationEffectArmV1::DerivationRefused(refusal)
                },
                units: Some(units),
                output: output.clone(),
            }
        };
        Ok(match derived {
            Ok(_) if injected_footprint_mismatch(invocation) => refusal(
                crate::edict_effects::EffectDerivationKind::FootprintMismatch,
                "injected fault: derived operations differ from their write set".to_owned(),
                units,
            ),
            Ok(derived) => {
                let used = derived.consumed();
                self.remaining = super::EchoOperationBudgetV1::new(
                    budget.steps().saturating_sub(used.steps()),
                    budget.read_bytes().saturating_sub(used.read_bytes()),
                    budget.write_bytes().saturating_sub(used.write_bytes()),
                );
                self.limits.max_steps = limits.max_steps.saturating_sub(used.steps());
                let mut patch = derived.patch().clone();
                let mut footprint = derived.footprint().clone();
                let warp_id = frontier.state().root().warp_id;
                if injected_outside_keys(invocation) {
                    // A node in a warp no key names.
                    footprint
                        .n_write
                        .insert_with_warp(crate::WarpId([0xee; 32]), crate::NodeId([0xee; 32]));
                }
                if injected_oversized_patch(invocation) {
                    let mut ops = patch.ops().to_vec();
                    ops.extend((0..=super::ACTION_BATCH_OPERATION_LIMIT_V1).map(|index| {
                        let mut id = [0xef; 32];
                        id[..8].copy_from_slice(&(index as u64).to_le_bytes());
                        crate::WarpOp::UpsertNode {
                            node: crate::NodeKey {
                                warp_id,
                                local_id: crate::NodeId(id),
                            },
                            record: crate::NodeRecord {
                                ty: crate::TypeId([0xef; 32]),
                            },
                        }
                    }));
                    patch = WarpTickPatchV1::new(
                        patch.policy_id(),
                        patch.rule_pack_id(),
                        patch.commit_status(),
                        patch.in_slots().to_vec(),
                        patch.out_slots().to_vec(),
                        ops,
                    );
                }
                EffectTickResultV1::Derived {
                    patch,
                    footprint,
                    units,
                    output,
                }
            }
            Err(error) => refusal(
                error.kind(),
                action_record::truncated_detail(&error.to_string()).to_owned(),
                units,
            ),
        })
    }
}

/// Whether a frame failure is a host fault rather than the effect's own
/// refusal: reserved storage could not be provisioned. Such a fault must
/// never become an Action decision (`EffectRangeReadError::HostAllocationFailed`).
#[cfg(feature = "trusted_runtime")]
fn is_host_fault(error: &crate::edict_effects::EffectFrameError) -> bool {
    use crate::edict_effects::{EffectFrameError as Frame, EffectRangeReadError as Read};
    use crate::edict_pure::EvaluationError as Eval;
    matches!(
        error,
        Frame::Read(Read::HostAllocationFailed)
            | Frame::Evaluation(Eval::HostAllocationFailed)
            | Frame::BoundedRead(crate::edict_read::ReadError::Evaluation(
                Eval::HostAllocationFailed
            ))
    )
}
