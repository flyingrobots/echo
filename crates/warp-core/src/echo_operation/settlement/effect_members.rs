// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! This module owns the settlement of one effect member of an Action batch
//! that does not abort (flyingrobots/echo#1258; ruling C021 rules 2, 4 and
//! 6; ruling C019 rule 4): a deferral stays pending, a refusal is terminal,
//! and a derived patch is checked for coverage and capacity before it
//! commits.

use super::super::effect_outcome::{
    EchoOperationEffectArmV1, EchoOperationEffectChargeV2, EchoOperationEffectResultV1,
};
use super::effects::{EffectSettlementV1, EvaluatedEffectV1, OperationAllowanceV1};
use super::selection::SelectionDecisionV1;
use super::*;

/// A conflict's blockers as receipt entries: each plan position of a holder
/// that took an entry. A holder that stayed pending (an effect deferred for
/// capacity) has none and is left out.
pub(super) fn entry_blockers(
    mut positions: Vec<u32>,
    entry_of_position: &[Option<u32>],
) -> Vec<u32> {
    // Translated in place: the selection pass already owns the vector.
    let mut kept = 0;
    for index in 0..positions.len() {
        let entry = usize::try_from(positions[index])
            .ok()
            .and_then(|position| entry_of_position.get(position).copied().flatten());
        if let Some(entry) = entry {
            positions[kept] = entry;
            kept += 1;
        }
    }
    positions.truncate(kept);
    positions
}

/// Settles one effect member. `None` keeps it pending with no receipt
/// entry: a D3 deferral or an M2 capacity deferral. Otherwise returns its
/// receipt disposition and decision; only a committed effect carries a
/// patch.
pub(super) fn settle_effect(
    effect: EchoOperationEffectPreparationV1,
    selected: &SelectionDecisionV1,
    allowance: &mut OperationAllowanceV1,
    operation_limit: usize,
) -> Result<
    Option<(TickReceiptDisposition, SchedulerEchoOperationDecisionV1)>,
    EchoOperationCommitErrorV1,
> {
    let EchoOperationEffectPreparationV1 {
        keys,
        invocation_id,
        admission,
        tariff,
        result,
    } = effect;
    let (arm, units, patch) = match (selected, result) {
        (SelectionDecisionV1::EffectDeferred(_), EffectTickResultV1::Deferred) => return Ok(None),
        // Refused stale before selection: it reserved nothing (D2).
        (
            SelectionDecisionV1::Decided,
            EffectTickResultV1::Refused {
                arm: arm @ EchoOperationEffectArmV1::RefusedStale { .. },
                units,
                ..
            },
        ) => (arm, units, None),
        (SelectionDecisionV1::EffectSelected, EffectTickResultV1::Refused { arm, units, .. }) => {
            if matches!(arm, EchoOperationEffectArmV1::Violated(_)) {
                // A violator aborts its unit before this pass.
                return Err(EchoOperationCommitErrorV1::AttributionIncomplete {
                    decided: 0,
                    entries: 0,
                });
            }
            (arm, units, None)
        }
        (
            SelectionDecisionV1::EffectSelected,
            EffectTickResultV1::Derived {
                patch,
                footprint,
                units,
                output,
            },
        ) => {
            let settled = allowance.settle(
                &keys,
                &EvaluatedEffectV1::Derived {
                    footprint: &footprint,
                    operations: patch.ops().len(),
                },
            );
            match settled {
                EffectSettlementV1::Committed => (
                    EchoOperationEffectArmV1::Committed {
                        patch_digest: patch.digest(),
                        footprint_digest: footprint_digest(&footprint),
                        observation_digest: super::super::effect_observation_digest_v1(&output),
                    },
                    Some(units),
                    Some(patch),
                ),
                EffectSettlementV1::DeferredCapacity => return Ok(None),
                EffectSettlementV1::RefusedOutsideKeys(uncovered) => (
                    EchoOperationEffectArmV1::RefusedOutsideKeys {
                        detail: action_record::truncated_detail(&uncovered.to_string()).to_owned(),
                    },
                    Some(units),
                    None,
                ),
                EffectSettlementV1::BudgetExceeded => (
                    EchoOperationEffectArmV1::BudgetExceeded {
                        operations: patch.ops().len() as u64,
                        limit: operation_limit as u64,
                    },
                    Some(units),
                    None,
                ),
                EffectSettlementV1::Failed => {
                    return Err(EchoOperationCommitErrorV1::AttributionIncomplete {
                        decided: 0,
                        entries: 0,
                    })
                }
            }
        }
        // The coordinator's pass and this one decide alike (one pure plan).
        _ => {
            return Err(EchoOperationCommitErrorV1::AttributionIncomplete {
                decided: 0,
                entries: 0,
            })
        }
    };
    let disposition = if patch.is_some() {
        TickReceiptDisposition::Applied
    } else {
        TickReceiptDisposition::Rejected(TickReceiptRejection::ExecutableOperationObstruction)
    };
    Ok(Some((
        disposition,
        SchedulerEchoOperationDecisionV1::Effect {
            result: Box::new(EchoOperationEffectResultV1 {
                invocation_id,
                admission,
                arm,
                charge: EchoOperationEffectChargeV2 { tariff, units },
                coordinate: None,
            }),
            patch,
        },
    )))
}

/// The digest of a derived footprint, as a fixed preparation's actual
/// footprint digest is taken.
fn footprint_digest(footprint: &Footprint) -> Hash {
    super::super::footprint_digest(footprint)
}
