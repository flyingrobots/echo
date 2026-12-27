// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns the `EOACT004` bytes of an effect Action's terminal arm
//! (tag 12) and of an evaluated effect held pending by an abort (tag 130),
//! for flyingrobots/echo#1258.
//!
//! Tag 12 body: the invocation `H32`, the admission evidence (the policy
//! `H32`, the maximum budget as three `u64` (steps, read bytes, write
//! bytes) and the admission `H32`, laid out as in FE), a sub-tag, the sub-tag's fields, then
//! the charge (`tariff` as a string, 0 and exact `u64` units or 1 alone for overflow of the `ambyte-tariff/3`
//! charge, flyingrobots/echo#1263). Sub-tags: 1 committed (patch digest, footprint
//! digest); 2 refused outside the keys (detail); 3 evaluation refused
//! (stage `u8`, detail, then a presence byte: 0, or 1 followed by the kept
//! observation `reads_digest` `H32`, `staged_digest` `H32`, `staged_count`
//! `u32`, present exactly at the evaluation stage, flyingrobots/echo#1290); 4 derivation refused (kind `u8`, detail); 5 M1
//! budget exceeded (operations `u64`, limit `u64`); 6 package changed; 7
//! violated (kind `u8`, detail); 8 refused stale (the claimed evaluation
//! basis identity `H32`). Sub-tag 1 appears only under a Commit
//! coordinate, sub-tag 7 only in an abort record. Tag 130 body: the
//! invocation `H32`, the admission evidence as in tag 12, and the completed
//! evaluation's output bytes.

use super::super::effect_outcome::EchoOperationEffectAdmissionV1;
use super::super::effect_outcome::{
    derivation_kind_code, derivation_kind_of_code, EchoOperationEffectArmV1 as Arm,
    EchoOperationEffectChargeV2, EchoOperationEffectDerivationRefusalV1,
    EchoOperationEffectEvaluationRefusalV1, EchoOperationEffectEvaluationStageV1,
    EchoOperationEffectFailedObservationV1, EchoOperationEffectResultV1,
};
use super::super::{EchoOperationBudgetV1, EchoOperationInvocationAdmissionIdV1};
use super::{push_string_u64, Reader, RecordError, Site};
use crate::ident::Hash;

fn push_admission(out: &mut Vec<u8>, admission: &EchoOperationEffectAdmissionV1) {
    out.extend_from_slice(&admission.policy_id);
    out.extend_from_slice(&admission.maximum_budget.steps.to_le_bytes());
    out.extend_from_slice(&admission.maximum_budget.read_bytes.to_le_bytes());
    out.extend_from_slice(&admission.maximum_budget.write_bytes.to_le_bytes());
    out.extend_from_slice(&admission.admission_id.as_hash());
}

fn read_admission(reader: &mut Reader<'_>) -> Result<EchoOperationEffectAdmissionV1, RecordError> {
    Ok(EchoOperationEffectAdmissionV1 {
        policy_id: reader.h32()?,
        maximum_budget: EchoOperationBudgetV1 {
            steps: reader.u64()?,
            read_bytes: reader.u64()?,
            write_bytes: reader.u64()?,
        },
        admission_id: EchoOperationInvocationAdmissionIdV1::from_recorded(reader.h32()?),
    })
}

/// The terminal effect tag.
pub(crate) const EFFECT_TAG: u8 = 12;
/// The pending tag of an evaluated effect under an abort.
pub(crate) const ABORTED_EFFECT_TAG: u8 = 130;

fn push_derivation(out: &mut Vec<u8>, refusal: &EchoOperationEffectDerivationRefusalV1) {
    out.push(derivation_kind_code(refusal.kind));
    push_string_u64(out, &refusal.detail);
}

fn read_derivation(
    reader: &mut Reader<'_>,
) -> Result<EchoOperationEffectDerivationRefusalV1, RecordError> {
    let kind = derivation_kind_of_code(reader.u8()?)
        .ok_or(RecordError("unknown effect derivation kind"))?;
    Ok(EchoOperationEffectDerivationRefusalV1 {
        kind,
        detail: reader.bounded_string_u64()?,
    })
}

/// A failure of the authored evaluation keeps its observation; a setup or
/// completion refusal has none (flyingrobots/echo#1290).
fn check_observation(refusal: &EchoOperationEffectEvaluationRefusalV1) -> Result<(), RecordError> {
    let evaluated = refusal.stage == EchoOperationEffectEvaluationStageV1::Evaluation;
    if evaluated == refusal.observation.is_some() {
        Ok(())
    } else {
        Err(RecordError(
            "an effect observation is kept exactly at the evaluation stage",
        ))
    }
}

/// Writes tag 12 and its body, without a coordinate.
pub(crate) fn push_effect_arm(
    out: &mut Vec<u8>,
    result: &EchoOperationEffectResultV1,
) -> Result<(), RecordError> {
    out.push(EFFECT_TAG);
    out.extend_from_slice(&result.invocation_id);
    push_admission(out, &result.admission);
    match &result.arm {
        Arm::Committed {
            patch_digest,
            footprint_digest,
            observation_digest,
        } => {
            out.push(1);
            out.extend_from_slice(patch_digest);
            out.extend_from_slice(footprint_digest);
            out.extend_from_slice(observation_digest);
        }
        Arm::RefusedOutsideKeys { detail } => {
            out.push(2);
            push_string_u64(out, detail);
        }
        Arm::EvaluationRefused(refusal) => {
            check_observation(refusal)?;
            out.push(3);
            out.push(refusal.stage.code());
            push_string_u64(out, &refusal.detail);
            match &refusal.observation {
                None => out.push(0),
                Some(observation) => {
                    out.push(1);
                    out.extend_from_slice(&observation.reads_digest);
                    out.extend_from_slice(&observation.staged_digest);
                    out.extend_from_slice(&observation.staged_count.to_le_bytes());
                }
            }
        }
        Arm::DerivationRefused(refusal) => {
            if refusal.is_violation() {
                return Err(RecordError("a violation is not a derivation refusal"));
            }
            out.push(4);
            push_derivation(out, refusal);
        }
        Arm::BudgetExceeded { operations, limit } => {
            if operations <= limit {
                return Err(RecordError("an M1 patch exceeds the limit"));
            }
            out.push(5);
            out.extend_from_slice(&operations.to_le_bytes());
            out.extend_from_slice(&limit.to_le_bytes());
        }
        Arm::PackageChanged => out.push(6),
        Arm::Violated(refusal) => {
            if !refusal.is_violation() {
                return Err(RecordError("a derivation refusal is not a violation"));
            }
            out.push(7);
            push_derivation(out, refusal);
        }
        Arm::RefusedStale {
            evaluation_basis_id,
        } => {
            out.push(8);
            out.extend_from_slice(evaluation_basis_id);
        }
    }
    push_string_u64(out, &result.charge.tariff);
    if let Some(units) = result.charge.units {
        out.push(0);
        out.extend_from_slice(&units.to_le_bytes());
    } else {
        check_overflow(&result.arm)?;
        out.push(1);
    }
    Ok(())
}

/// Reads a tag 12 body at `site`, without a coordinate.
pub(super) fn read_effect_arm(
    site: Site,
    reader: &mut Reader<'_>,
) -> Result<EchoOperationEffectResultV1, RecordError> {
    let result = read_effect_body(reader)?;
    check_effect_site(&result.arm, site)?;
    Ok(result)
}

/// A committed effect has a Commit coordinate; a violator appears only in
/// an abort record (ruling C021 rule 7).
pub(super) fn check_effect_site(arm: &Arm, site: Site) -> Result<(), RecordError> {
    let legal = match arm {
        Arm::Committed { .. } => site == Site::Commit,
        Arm::Violated(_) => site != Site::Commit,
        _ => true,
    };
    if legal {
        Ok(())
    } else {
        Err(RecordError("an effect arm is illegal at its site"))
    }
}

/// Reads a tag 12 body, without a coordinate or a site check.
pub(super) fn read_effect_body(
    reader: &mut Reader<'_>,
) -> Result<EchoOperationEffectResultV1, RecordError> {
    let invocation_id = reader.h32()?;
    let admission = read_admission(reader)?;
    let sub_tag = reader.u8()?;
    let arm = match sub_tag {
        1 => Arm::Committed {
            patch_digest: reader.h32()?,
            footprint_digest: reader.h32()?,
            observation_digest: reader.h32()?,
        },
        2 => Arm::RefusedOutsideKeys {
            detail: reader.bounded_string_u64()?,
        },
        3 => {
            let stage = EchoOperationEffectEvaluationStageV1::from_code(reader.u8()?)
                .ok_or(RecordError("unknown effect evaluation stage"))?;
            let detail = reader.bounded_string_u64()?;
            let observation = match reader.u8()? {
                0 => None,
                1 => Some(EchoOperationEffectFailedObservationV1 {
                    reads_digest: reader.h32()?,
                    staged_digest: reader.h32()?,
                    staged_count: reader.u32()?,
                }),
                _ => return Err(RecordError("unknown effect observation presence")),
            };
            let refusal = EchoOperationEffectEvaluationRefusalV1 {
                stage,
                detail,
                observation,
            };
            check_observation(&refusal)?;
            Arm::EvaluationRefused(refusal)
        }
        4 => {
            let refusal = read_derivation(reader)?;
            if refusal.is_violation() {
                return Err(RecordError("a violation is not a derivation refusal"));
            }
            Arm::DerivationRefused(refusal)
        }
        5 => {
            let (operations, limit) = (reader.u64()?, reader.u64()?);
            if operations <= limit {
                return Err(RecordError("an M1 patch exceeds the limit"));
            }
            Arm::BudgetExceeded { operations, limit }
        }
        6 => Arm::PackageChanged,
        7 => {
            let refusal = read_derivation(reader)?;
            if !refusal.is_violation() {
                return Err(RecordError("a derivation refusal is not a violation"));
            }
            Arm::Violated(refusal)
        }
        8 => Arm::RefusedStale {
            evaluation_basis_id: reader.h32()?,
        },
        _ => return Err(RecordError("unknown effect sub-tag")),
    };
    let tariff = reader.bounded_string_u64()?;
    let units = match reader.u8()? {
        0 => Some(reader.u64()?),
        1 => {
            check_overflow(&arm)?;
            None
        }
        _ => return Err(RecordError("unknown effect charge tag")),
    };
    Ok(EchoOperationEffectResultV1 {
        invocation_id,
        admission,
        arm,
        charge: EchoOperationEffectChargeV2 { tariff, units },
        coordinate: None,
    })
}

/// Writes tag 130: an evaluated effect held pending by an abort.
pub(super) fn push_aborted_effect(
    out: &mut Vec<u8>,
    invocation_id: &Hash,
    admission: &EchoOperationEffectAdmissionV1,
    output: &[u8],
) {
    out.push(ABORTED_EFFECT_TAG);
    out.extend_from_slice(invocation_id);
    push_admission(out, admission);
    super::push_observation(out, output);
}

/// Reads a tag 130 body.
pub(super) fn read_aborted_effect(
    reader: &mut Reader<'_>,
) -> Result<(Hash, EchoOperationEffectAdmissionV1, Vec<u8>), RecordError> {
    Ok((
        reader.h32()?,
        read_admission(reader)?,
        reader.bytes_u64()?.to_vec(),
    ))
}

// A sequence may overflow while accumulating a refused stage's charge.
fn check_overflow(arm: &Arm) -> Result<(), RecordError> {
    match arm {
        Arm::EvaluationRefused(_) | Arm::DerivationRefused(_) | Arm::Violated(_) => Ok(()),
        _ => Err(RecordError(
            "overflow requires a refused evaluation or derivation",
        )),
    }
}

#[cfg(test)]
#[path = "effect_arm_tests.rs"]
mod tests;
